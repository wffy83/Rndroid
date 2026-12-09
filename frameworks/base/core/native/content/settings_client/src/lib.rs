// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! D01-D03 system_server clients for the published API-34 SettingsProvider.
//!
//! Role and Package retain their typed fact contracts at their own owner boundaries. This client
//! performs every fact read through the one ActivityThread-backed `NativeContentResolver`, so
//! even the process-local SettingsProvider follows AMS authority resolution and ActivityThread
//! installation. Global and Secure retain their original ContentProviderHolder references;
//! system_server does not keep a Settings value cache or generation tracker.

#![allow(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;

#[cfg(not(native_framework_libcore))]
extern crate self as native_content_settings_client;
#[cfg(not(native_framework_libcore))]
extern crate native_configuration;
#[cfg(not(native_framework_libcore))]
extern crate native_content_runtime;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_log_wtf;
#[cfg(not(native_framework_libcore))]
extern crate native_remote_callback;
#[cfg(not(native_framework_libcore))]
extern crate native_uri;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use crate::native_content_runtime::{
    ContentArguments, ContentCall, ContentError, ContentObserverRegistration,
    ContentObserverServiceEndpoint, ContentObserverTransport, ContentQuery, ContentUri,
    ContentValue, NativeContentResolver, ContentResolverClient, ProviderLeaseClient, USER_ALL,
};
use std::collections::BTreeMap;
use std::sync::Arc;
mod display;
pub use display::NativeDisplaySettingsClient;
mod app_standby;
pub use app_standby::NativeAppStandbySettingsClient;
mod integers;
pub use integers::{NativeMessagingSettingsObserverClient, NativeSettingsIntClient,
    NativeZenSettingsObserverClient};
mod window_manager;
pub use window_manager::{NativeWindowManagerSettingsClient, WindowManagerObservedSetting};
mod wm_display;
pub use wm_display::{NativeWmDisplaySettingsClient, WmDisplayObservedSetting};
mod ui_mode;
pub use ui_mode::NativeUiModeSettingsClient;
mod accessibility_shortcut;
pub use accessibility_shortcut::NativeAccessibilityShortcutSettingsClient;
mod policy;
pub use policy::NativePolicySettingsClient;
mod device_policy_constants;
pub use device_policy_constants::NativeDevicePolicyConstantsSettingsClient;
mod input;
pub use input::{InputKeyboardFlagError, InputObservedSetting, NativeInputSettingsClient};
mod compat;
pub use compat::NativeCompatSettingsClient;
mod name_value_cache;
#[cfg(not(native_framework_libcore))]
mod logging;
#[cfg(native_framework_libcore)]
use crate::native_settings_name_value_cache_owner::logging;
mod app_context;
pub use app_context::{NativeAppContextSettingsClient, RequiredIntError};
/// Original Settings.Config Android API on its same shared provider/client holder.
pub mod config_sdk;
#[cfg(target_os = "android")]
pub mod config_monitor;

const SETTINGS_AUTHORITY: &str = "settings";
const SYSTEM_USER_ID: i32 = 0;
const SYSTEM_UID: u32 = 1_000;
const SYSTEM_PACKAGE: &str = "android";

const CALL_GET_GLOBAL: &str = "GET_global";
const CALL_GET_SECURE: &str = "GET_secure";
const CALL_GET_SYSTEM: &str = "GET_system";
const CALL_PUT_GLOBAL: &str = "PUT_global";
const CALL_PUT_SECURE: &str = "PUT_secure";
const CALL_PUT_SYSTEM: &str = "PUT_system";
const ARG_USER: &str = "_user";
const ARG_VALUE: &str = "value";

const SECURE_ASSISTANT: &str = "assistant";
const SECURE_DIALER_DEFAULT_APPLICATION: &str = "dialer_default_application";
const SECURE_SMS_DEFAULT_APPLICATION: &str = "sms_default_application";
const SECURE_EMERGENCY_ASSISTANCE_APPLICATION: &str = "emergency_assistance_application";
const SECURE_USER_SETUP_COMPLETE: &str = "user_setup_complete";
const GLOBAL_PACKAGE_VERIFIER_TIMEOUT: &str = "verifier_timeout";
const GLOBAL_PACKAGE_STREAMING_VERIFIER_TIMEOUT: &str = "streaming_verifier_timeout";
const GLOBAL_PACKAGE_VERIFIER_DEFAULT_RESPONSE: &str = "verifier_default_response";
const GLOBAL_PACKAGE_VERIFIER_INCLUDE_ADB: &str = "verifier_verify_adb_installs";
const GLOBAL_APP_INTEGRITY_VERIFICATION_TIMEOUT: &str = "app_integrity_verification_timeout";
const GLOBAL_INTEGRITY_CHECK_INCLUDES_RULE_PROVIDER: &str =
    "integrity_check_includes_rule_provider";
const GLOBAL_FORCE_ALLOW_ON_EXTERNAL: &str = "force_allow_on_external";
const GLOBAL_SYS_STORAGE_THRESHOLD_PERCENTAGE: &str = "sys_storage_threshold_percentage";
const GLOBAL_SYS_STORAGE_THRESHOLD_MAX_BYTES: &str = "sys_storage_threshold_max_bytes";
const GLOBAL_SYS_STORAGE_FULL_THRESHOLD_BYTES: &str = "sys_storage_full_threshold_bytes";
const GLOBAL_APP_OPS_CONSTANTS: &str = "app_ops_constants";
const GLOBAL_BINDER_CALLS_STATS: &str = "binder_calls_stats";
const GLOBAL_BINDER_CALLS_STATS_URI: &str = "content://settings/global/binder_calls_stats";
const GLOBAL_BROADCAST_FG_CONSTANTS_URI: &str =
    "content://settings/global/broadcast_fg_constants";
const GLOBAL_BROADCAST_BG_CONSTANTS_URI: &str =
    "content://settings/global/broadcast_bg_constants";
const GLOBAL_BROADCAST_FG_CONSTANTS: &str = "broadcast_fg_constants";
const GLOBAL_BROADCAST_BG_CONSTANTS: &str = "broadcast_bg_constants";
const GLOBAL_ADB_ENABLED: &str = "adb_enabled";
const GLOBAL_ADB_ENABLED_URI: &str = "content://settings/global/adb_enabled";
const GLOBAL_ADB_WIFI_ENABLED: &str = "adb_wifi_enabled";
const GLOBAL_ADB_WIFI_ENABLED_URI: &str = "content://settings/global/adb_wifi_enabled";
const GLOBAL_ADB_ALLOWED_CONNECTION_TIME: &str = "adb_allowed_connection_time";
const GLOBAL_ADB_ALLOWED_CONNECTION_TIME_URI: &str =
    "content://settings/global/adb_allowed_connection_time";
const GLOBAL_ADB_DISCONNECT_SESSIONS_ON_REVOKE: &str =
    "adb_disconnect_sessions_on_revoke";
const GLOBAL_LOW_POWER_MODE_TRIGGER_LEVEL: &str = "low_power_trigger_level";
const GLOBAL_LOW_POWER_MODE_TRIGGER_LEVEL_URI: &str =
    "content://settings/global/low_power_trigger_level";
const GLOBAL_BATTERY_STATS_CONSTANTS: &str = "battery_stats_constants";
const GLOBAL_BATTERY_STATS_CONSTANTS_URI: &str =
    "content://settings/global/battery_stats_constants";
const GLOBAL_BATTERY_CHARGING_STATE_UPDATE_DELAY: &str = "battery_charging_state_update_delay";
const GLOBAL_BATTERY_CHARGING_STATE_UPDATE_DELAY_URI: &str =
    "content://settings/global/battery_charging_state_update_delay";
const GLOBAL_APPOP_HISTORY_PARAMETERS: &str = "appop_history_parameters";
const GLOBAL_APP_OPS_CONSTANTS_URI: &str = "content://settings/global/app_ops_constants";
const GLOBAL_APPOP_HISTORY_PARAMETERS_URI: &str =
    "content://settings/global/appop_history_parameters";

const DEFAULT_STORAGE_THRESHOLD_PERCENTAGE: i32 = 5;
const DEFAULT_STORAGE_THRESHOLD_MAX_BYTES: i64 = 500 * 1_024 * 1_024;
const DEFAULT_STORAGE_FULL_THRESHOLD_BYTES: i64 = 1_024 * 1_024;
const DEFAULT_APP_INTEGRITY_VERIFICATION_TIMEOUT_MILLIS: i64 = 30 * 1_000;
const DEFAULT_ADB_ALLOWED_CONNECTION_TIME_MILLIS: i64 = 7 * 24 * 60 * 60 * 1_000;
const DEFAULT_PACKAGE_VERIFIER_TIMEOUT_MILLIS: i64 = 10 * 1_000;
const DEFAULT_PACKAGE_STREAMING_VERIFIER_TIMEOUT_MILLIS: i64 = 3 * 1_000;
const DEFAULT_PACKAGE_VERIFIER_RESPONSE: i32 = 1;

/// Shared system-server Settings reader. Consumer handles clone its Arc, never its holders.
pub struct NativeSystemServerSettingsClient {
    resolver: NativeContentResolver,
}

/// The original Settings.System, Settings.Secure and Settings.Global namespaces.
#[derive(Clone, Copy)]
pub enum SettingsNamespace {
    System,
    Secure,
    Global,
}
impl SettingsNamespace {
    fn method(self) -> &'static str {
        match self {
            Self::System => CALL_GET_SYSTEM,
            Self::Secure => CALL_GET_SECURE,
            Self::Global => CALL_GET_GLOBAL,
        }
    }
    fn uri_prefix(self) -> &'static str {
        match self {
            Self::System => "content://settings/system/",
            Self::Secure => "content://settings/secure/",
            Self::Global => "content://settings/global/",
        }
    }
}

// DPMS's Injector receives this tagged Context, unlike the other D01-D03 consumers.
// Keep their untagged attachment check intact and retain the actual derived resolver.
fn device_policy_settings_client(resolver: NativeContentResolver)
    -> Result<Arc<NativeSystemServerSettingsClient>, ContentError> {
    let attribution = resolver.attribution();
    if attribution.calling_pid <= 0
        || attribution.calling_uid != SYSTEM_UID
        || attribution.calling_package != SYSTEM_PACKAGE
        || attribution.attribution_tag.as_deref() != Some("DevicePolicyManagerService")
    {
        return Err(ContentError::Operation(
            "DevicePolicy Settings clients require their derived android/system_server Context"
                .to_owned()));
    }
    Ok(Arc::new(NativeSystemServerSettingsClient { resolver }))
}

/// Owner-neutral typed handle for Role's four legacy `Settings.Secure` reads.
///
/// Integration wraps this concrete handle in its own local adapter implementing Role's consumer
/// trait. Keeping that trait out of this crate prevents Content from depending back on Role.
#[derive(Clone)]
pub struct NativeRoleLegacySecureSettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
}

/// Owner-neutral live Settings.Global inputs for API-34 ordinary APK verification.
///
/// Package's verifier owner retains policy decisions and timeout lower-bound clamps. This handle
/// only reproduces the four `Settings.Global.get*` operations and their malformed/missing-value
/// defaults through the one system ContentResolver.
#[derive(Clone)]
pub struct NativePackageApkVerifierSettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
}

/// Owner-neutral typed handle for Package's App Integrity timeout and App Integrity's live
/// rule-provider inclusion setting. Both values remain owned by Settings.Global and are read
/// afresh through the same system ContentResolver used by every other D01-D03 Settings consumer.
#[derive(Clone)]
pub struct NativeAppIntegritySettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
}

#[derive(Clone)]
pub struct NativePackageInstallerInstallVolumeSettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
}

#[derive(Clone)]
pub struct NativeStorageLowFullReserveSettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
}

/// ExtServices' original Service base Context resolver for the two live Global reads in
/// `StorageManager.getStorageLowBytes`. This handle is retained for that Service's lifetime;
/// it never borrows the unrelated system_server Settings attachment or caches scalar values.
#[derive(Clone)]
pub struct NativeAppStorageThresholdSettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
}
impl NativeAppStorageThresholdSettingsClient {
    /// Settings.Global.getInt(SYS_STORAGE_THRESHOLD_PERCENTAGE, 5).
    pub fn threshold_percentage(&self) -> Result<i32, ContentError> {
        self.client.read_name_value_typed(CALL_GET_GLOBAL,
            GLOBAL_SYS_STORAGE_THRESHOLD_PERCENTAGE, SYSTEM_USER_ID).map(|value| {
            value.and_then(|value| native_decimal_parse::i32_from_utf16(
                &value.to_utf16_vec())).unwrap_or(DEFAULT_STORAGE_THRESHOLD_PERCENTAGE)
        })
    }

    /// Settings.Global.getLong(SYS_STORAGE_THRESHOLD_MAX_BYTES, 500 MiB).
    pub fn threshold_max_bytes(&self) -> Result<i64, ContentError> {
        self.client.read_name_value_typed(CALL_GET_GLOBAL,
            GLOBAL_SYS_STORAGE_THRESHOLD_MAX_BYTES, SYSTEM_USER_ID).map(|value| {
            value.and_then(|value| native_decimal_parse::i64_from_utf16(
                &value.to_utf16_vec())).unwrap_or(DEFAULT_STORAGE_THRESHOLD_MAX_BYTES)
        })
    }
}

/// Attach one Settings.Global provider holder to the actual ExtServices Service Context.
/// The caller retains this view across both `getStorageLowBytes` reads and later requests.
pub fn attach_app_storage_threshold_settings(
    resolver: NativeContentResolver,
) -> NativeAppStorageThresholdSettingsClient {
    NativeAppStorageThresholdSettingsClient {
        client: Arc::new(NativeSystemServerSettingsClient { resolver }),
    }
}

/// StorageStatsService H's live Global quota switch over the existing Context resolver.
#[derive(Clone)]
pub struct NativeStorageStatsSettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
}
impl NativeStorageStatsSettingsClient {
    /// API-34 Settings.Global.getInt(ENABLE_CACHE_QUOTA_CALCULATION, 1) != 0.
    /// Every Handler delivery reads again; malformed/missing values retain the default 1.
    pub fn cache_quota_calculations_enabled(&self) -> Result<bool, String> {
        self.client.read_name_value(CALL_GET_GLOBAL,
            "enable_cache_quota_calculation", SYSTEM_USER_ID).map(|value| {
            value.and_then(|value| native_decimal_parse::i32_from_utf16(
                &value.to_utf16_vec())).unwrap_or(1) != 0
        })
    }
}

/// DevicePolicy's phase-480 monotonic setup observation through the shared system resolver.
#[derive(Clone)]
pub struct NativeDevicePolicySetupSettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
}

/// AppOps' exact two live Global Settings inputs over the shared system resolver.
#[derive(Clone)]
pub struct NativeAppOpsGlobalSettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
}

/// BinderCallsStatsService's one Global value and exact observer URI. The service retains its
/// SettingsObserver, parsing, policy and BackgroundThread; this handle retains no setting value.
#[derive(Clone)]
pub struct NativeBinderCallsStatsSettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
}

/// ActivityManager's BroadcastConstants inputs.  The queue owner retains parsing and policy;
/// this handle only reaches the already shared system-server Settings resolver and registrations.
#[derive(Clone)]
pub struct NativeBroadcastSettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
}

/// AdbService's two live Global settings. The service retains both observer registrations and
/// both transport states; this handle performs only the original ContentResolver operations.
#[derive(Clone)]
pub struct NativeAdbGlobalSettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
}

/// BatteryService's one Global value and exact phase-550 observer URI.
#[derive(Clone)]
pub struct NativeBatteryGlobalSettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
}

/// BatteryStatsImpl's two observed Global settings. Parsing and live policy remain in BSS.
#[derive(Clone)]
pub struct NativeBatteryStatsGlobalSettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
}

/// DropBox's Global settings over the same system-server Settings client as other consumers.
#[derive(Clone)]
pub struct NativeDropBoxSettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
}

/// TARE's one Global enabled-mode read and its three original ContentObserver URIs.
#[derive(Clone)]
pub struct NativeTareSettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
}

/// RKS's one FeatureFlagUtils input over the existing system Context/Global provider holder.
#[derive(Clone)]
pub struct NativeRecoverableKeyStoreSettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
}

/// LSS's Global input, over the same system Context resolver/provider holder as RKS.
/// This handle owns no provisioning state or private Settings value cache.
#[derive(Clone)]
pub struct NativeLockSettingsSettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
}

/// Power's admitted Global reads/writes on the existing resolver and shared provider holder.
/// Constructing this handle performs no provider lookup and creates no cache or worker.
#[derive(Clone)]
pub struct NativePowerSettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
}

/// AlarmManagerService's per-user System settings over the shared system Context resolver.
/// The handle retains the original provider holder, not either setting value.
#[derive(Clone)]
pub struct NativeAlarmClockSettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
}
impl NativeAlarmClockSettingsClient {
    /// DateFormat.is24HourFormat reads this setting for the alarm's target user before
    /// consulting the Context Resources locale. A missing setting is distinct from "12".
    pub fn time_12_24(&self, user_id: i32) -> Result<Option<String>, ContentError> {
        self.client.read_name_value_typed(CALL_GET_SYSTEM, "time_12_24", user_id)
    }

    /// Settings.System.putStringForUser on AlarmHandler message 2. The caller ignores the
    /// returned boolean, but only a transport RemoteException may turn it into false.
    pub fn put_next_alarm_formatted(&self, user_id: i32, value: &str)
        -> Result<bool, ContentError> {
        self.client.write_system_string_for_user("next_alarm_formatted", value, user_id)
    }
}
impl NativePowerSettingsClient {
    /// Original BatterySaverPolicy Global string read on this same resolver/provider holder.
    pub fn battery_saver_policy_string(&self, name: &str) -> Result<Option<String>, ContentError> {
        self.client.read_name_value_typed(CALL_GET_GLOBAL, name, SYSTEM_USER_ID)
    }
    /// PMS.Constants uses the system Context's existing Global holder; no private cache.
    pub fn power_manager_constants(&self) -> Result<Option<String>, ContentError> {
        self.client.read_name_value_typed(CALL_GET_GLOBAL, "power_manager_constants", SYSTEM_USER_ID)
    }

    pub fn register_power_manager_constants_observer(&self,
        service: Arc<dyn ContentObserverServiceEndpoint>, observer: Arc<dyn ContentObserverTransport>,
        target_sdk: i32) -> Result<Option<ContentObserverRegistration>, ContentError> {
        self.client.resolver.register_content_observer(service,
            &ContentUri::parse("content://settings/global/power_manager_constants")?,
            false, observer, SYSTEM_USER_ID, target_sdk)
    }

    /// The original BatterySaverStateMachine and Policy individual Global registrations.
    /// A later failure must not unregister an earlier URI or release their same observer.
    pub fn register_battery_saver_observer(&self,
        service: &Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>, name: &str, target_sdk: i32)
        -> Result<bool, ContentError> {
        self.client.resolver.register_retained_content_observer(service,
            &ContentUri::parse(format!("content://settings/global/{name}"))?,
            false, observer, SYSTEM_USER_ID, target_sdk)
    }

    /// Shares the existing resolver/provider holders with original Framework Settings readers.
    pub fn integers(&self) -> NativeSettingsIntClient {
        NativeSettingsIntClient::new(self.client.clone())
    }
    /// AttentionDetector's live Settings.Secure.ADAPTIVE_SLEEP read. USER_CURRENT is passed
    /// unchanged to SettingsProvider, whose original AMS incoming-user gate resolves it.
    pub fn adaptive_sleep_enabled(&self) -> Result<bool, ContentError> {
        self.client.read_name_value_typed(CALL_GET_SECURE, "adaptive_sleep", -2).map(|value| {
            value.and_then(|value| native_decimal_parse::i32_from_utf16(
                &value.to_utf16_vec())).unwrap_or(0) == 1
        })
    }

    /// AttentionDetector: descendants=false, USER_ALL; the caller owns its main-Looper Handler.
    pub fn register_adaptive_sleep_observer(&self,
        service: Arc<dyn ContentObserverServiceEndpoint>, observer: Arc<dyn ContentObserverTransport>,
        target_sdk: i32) -> Result<Option<ContentObserverRegistration>, ContentError> {
        self.client.resolver.register_content_observer(service,
            &ContentUri::parse("content://settings/secure/adaptive_sleep")?, false, observer, -1, target_sdk)
    }

    pub fn get_global_i32(&self, name: &str, default_value: i32) -> Result<i32, String> {
        self.client.read_name_value(CALL_GET_GLOBAL, name, SYSTEM_USER_ID).map(|value| {
            value.and_then(|value| native_decimal_parse::i32_from_utf16(
                &value.to_utf16_vec())).unwrap_or(default_value)
        })
    }

    /// AOSP putInt returns false on the shared client's RemoteException branch. Power's
    /// current Java callers ignore this bool; other failures are not converted to success.
    pub fn put_global_i32(&self, name: &str, value: i32) -> Result<bool, ContentError> {
        self.client.write_global_int(name, value)
    }
}
impl NativeLockSettingsSettingsClient {
    /// Settings.Global.getInt(DEVICE_PROVISIONED, 0) != 0, preserving Integer.parseInt
    /// decimal digits/sign/overflow/default behavior through the existing libcore primitive.
    pub fn device_provisioned(&self) -> Result<bool, String> {
        self.client.read_name_value(CALL_GET_GLOBAL, "device_provisioned", SYSTEM_USER_ID)
            .map(|value| value.and_then(|value| native_decimal_parse::i32_from_utf16(
                &value.to_utf16_vec())).unwrap_or(0) != 0)
    }
}

/// Preserve the failed owner edge; neither failure means the flag is absent or disabled.
#[derive(Debug)]
pub enum RecoverableKeyStoreFlagError {
    /// Existing Settings client error boundary (complete Throwable transport remains pending).
    Settings(String),
    /// Original shared SystemProperties failure and its lifetime.
    Property(crate::native_feature_flag_utils_client::PropertyError),
}
impl std::fmt::Display for RecoverableKeyStoreFlagError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Settings(error) => f.write_str(error),
            Self::Property(error) => write!(f, "{error}") }
    }
}
impl std::error::Error for RecoverableKeyStoreFlagError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Property(error) => Some(error), Self::Settings(_) => None }
    }
}
impl NativeRecoverableKeyStoreSettingsClient {
    pub fn lockscreen_transfer_enabled(&self) -> Result<bool, RecoverableKeyStoreFlagError> {
        // No private ContentResolver, Settings cache, root UID, or explicit foreign-user override.
        // The actual read preserves the same acquisition, identity and fallback behavior used
        // by the existing system-server Settings consumers.
        let value = self.client.read_name_value(CALL_GET_GLOBAL,
            "settings_enable_lockscreen_transfer_api", SYSTEM_USER_ID)
            .map_err(RecoverableKeyStoreFlagError::Settings)?;
        crate::native_feature_flag_utils_client::lockscreen_transfer_enabled(value.as_deref())
            .map_err(RecoverableKeyStoreFlagError::Property)
    }
}

impl NativeDropBoxSettingsClient {
    /// DropBox's same Global provider lookup, retaining the original failure/readout.
    pub fn get_string_original(&self, name: &str) -> Result<Option<String>, native_handler_runtime::CallbackFailure> {
        self.client.read_name_value_typed(CALL_GET_GLOBAL, name, SYSTEM_USER_ID)
            .map_err(ContentError::into_callback_failure)
    }
    /// Original Global.getInt for DropBox quotas: only missing/malformed text defaults.
    pub fn get_int_original(&self, name: &str, default: i32) -> Result<i32, native_handler_runtime::CallbackFailure> {
        NativeSettingsIntClient::new(self.client.clone()).global(name, default)
    }

    /// API-34 DropBox phase 500: whole Global table, descendants, system Context user.
    /// The caller supplies the observer bound to the boot-calling main Handler and retains
    /// the registration; this does not create a second resolver or observer registry.
    pub fn register_global_observer(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        target_sdk: i32,
    ) -> Result<ContentObserverRegistration, String> {
        let uri = ContentUri::parse("content://settings/global")
            .map_err(|error| format!("parsing DropBox Global URI: {error}"))?;
        self.client
            .resolver
            .register_content_observer(service, &uri, true, observer, SYSTEM_USER_ID, target_sdk)
            .map_err(|error| format!("registering DropBox Global observer: {error}"))?
            .ok_or_else(|| "ContentService ignored DropBox Global observer".to_owned())
    }

    pub fn get_string(&self, name: &str) -> Result<Option<String>, String> {
        self.client
            .read_name_value(CALL_GET_GLOBAL, name, SYSTEM_USER_ID)
    }
}

/// Frozen owner-neutral typed handles for D01-D03 composition.
pub struct NativeD01D03SettingsConsumerAttachments {
    recoverable_key_store: NativeRecoverableKeyStoreSettingsClient,
    lock_settings: NativeLockSettingsSettingsClient,
    role_legacy_secure_settings: NativeRoleLegacySecureSettingsClient,
    package_apk_verifier: NativePackageApkVerifierSettingsClient,
    app_integrity: NativeAppIntegritySettingsClient,
    package_installer_install_volume: NativePackageInstallerInstallVolumeSettingsClient,
    storage_low_full_reserve: NativeStorageLowFullReserveSettingsClient,
    device_policy_setup: NativeDevicePolicySetupSettingsClient,
    app_ops_global: NativeAppOpsGlobalSettingsClient,
    binder_calls_stats: NativeBinderCallsStatsSettingsClient,
    broadcast: NativeBroadcastSettingsClient,
    adb: NativeAdbGlobalSettingsClient,
    battery: NativeBatteryGlobalSettingsClient,
    battery_stats: NativeBatteryStatsGlobalSettingsClient,
    dropbox: NativeDropBoxSettingsClient,
}

impl NativeD01D03SettingsConsumerAttachments {
    /// The same Framework Settings resolver and provider holders for system services.
    pub fn system_server_settings(&self) -> Arc<NativeSystemServerSettingsClient> {
        Arc::clone(&self.app_ops_global.client)
    }

    /// Original process-shared Settings integer reader over this Context's resolver.
    pub fn integers(&self) -> NativeSettingsIntClient {
        NativeSettingsIntClient::new(self.app_ops_global.client.clone())
    }

    pub fn compat(&self) -> NativeCompatSettingsClient {
        NativeCompatSettingsClient { client: self.app_ops_global.client.clone() }
    }
    pub fn display(&self) -> NativeDisplaySettingsClient {
        NativeDisplaySettingsClient::new(self.app_ops_global.client.clone())
    }
    /// SensorPrivacy uses the same Context-backed provider holders as the other system services.
    pub fn sensor_privacy(&self) -> NativeSensorPrivacySettingsClient {
        NativeSensorPrivacySettingsClient { client: self.app_ops_global.client.clone() }
    }
    pub fn power(&self) -> NativePowerSettingsClient {
        NativePowerSettingsClient { client: self.app_ops_global.client.clone() }
    }
    /// Policy's shortcut controller uses the same Context resolver and Secure holder.
    pub fn accessibility_shortcut(&self) -> NativeAccessibilityShortcutSettingsClient {
        NativeAccessibilityShortcutSettingsClient { client: self.app_ops_global.client.clone() }
    }
    /// Policy observes its own fourteen URIs on this same already attached resolver.
    pub fn policy(&self) -> NativePolicySettingsClient {
        NativePolicySettingsClient { client: self.app_ops_global.client.clone() }
    }
    /// DPMS observes and reloads its Global constants through this same resolver/holder.
    pub fn device_policy_constants(&self) -> NativeDevicePolicyConstantsSettingsClient {
        NativeDevicePolicyConstantsSettingsClient {
            client: self.app_ops_global.client.clone(),
        }
    }
    /// Input's ten SettingsObserver entries reuse the existing Context resolver and holders.
    pub fn input(&self) -> NativeInputSettingsClient {
        NativeInputSettingsClient::new(self.app_ops_global.client.clone())
    }
    /// UsageStatsService's existing shared Global provider, not another settings cache.
    pub fn usage_stats(&self) -> NativeUsageStatsSettingsClient {
        NativeUsageStatsSettingsClient { client: self.app_ops_global.client.clone() }
    }
    /// AppStandby observes two Global URIs and reads their values through this same resolver.
    pub fn app_standby(&self) -> NativeAppStandbySettingsClient {
        NativeAppStandbySettingsClient { client: self.app_ops_global.client.clone() }
    }
    /// StorageStatsService's same system Context resolver; the Handler owns refresh timing.
    pub fn storage_stats(&self) -> NativeStorageStatsSettingsClient {
        NativeStorageStatsSettingsClient { client: self.app_ops_global.client.clone() }
    }
    pub fn tare(&self) -> NativeTareSettingsClient {
        NativeTareSettingsClient { client: self.app_ops_global.client.clone() }
    }
    pub fn alarm_clock(&self) -> NativeAlarmClockSettingsClient {
        NativeAlarmClockSettingsClient { client: self.app_ops_global.client.clone() }
    }
    pub fn lock_settings(&self) -> NativeLockSettingsSettingsClient {
        self.lock_settings.clone()
    }
    pub fn recoverable_key_store(&self) -> NativeRecoverableKeyStoreSettingsClient {
        self.recoverable_key_store.clone()
    }
    pub fn dropbox(&self) -> NativeDropBoxSettingsClient {
        self.dropbox.clone()
    }

    pub fn role_legacy_secure_settings(&self) -> NativeRoleLegacySecureSettingsClient {
        self.role_legacy_secure_settings.clone()
    }

    pub fn app_integrity(&self) -> NativeAppIntegritySettingsClient {
        self.app_integrity.clone()
    }

    pub fn package_apk_verifier(&self) -> NativePackageApkVerifierSettingsClient {
        self.package_apk_verifier.clone()
    }

    pub fn package_installer_install_volume(
        &self,
    ) -> NativePackageInstallerInstallVolumeSettingsClient {
        self.package_installer_install_volume.clone()
    }

    pub fn storage_low_full_reserve(&self) -> NativeStorageLowFullReserveSettingsClient {
        self.storage_low_full_reserve.clone()
    }

    pub fn device_policy_setup(&self) -> NativeDevicePolicySetupSettingsClient {
        self.device_policy_setup.clone()
    }

    pub fn app_ops_global(&self) -> NativeAppOpsGlobalSettingsClient {
        self.app_ops_global.clone()
    }

    pub fn binder_calls_stats(&self) -> NativeBinderCallsStatsSettingsClient {
        self.binder_calls_stats.clone()
    }

    pub fn broadcast(&self) -> NativeBroadcastSettingsClient {
        self.broadcast.clone()
    }

    pub fn adb(&self) -> NativeAdbGlobalSettingsClient {
        self.adb.clone()
    }

    pub fn battery(&self) -> NativeBatteryGlobalSettingsClient {
        self.battery.clone()
    }

    pub fn battery_stats(&self) -> NativeBatteryStatsGlobalSettingsClient {
        self.battery_stats.clone()
    }
}

/// SensorPrivacy's live Global setting; no private provider or value cache.
#[derive(Clone)]
pub struct NativeSensorPrivacySettingsClient { client: Arc<NativeSystemServerSettingsClient> }
impl NativeSensorPrivacySettingsClient {
    /// SensorPrivacyServiceImpl.registerSettingsObserver: the system Context's resolver,
    /// no descendants, no initial replay. Registration never acquires a second provider.
    pub fn register_explicit_user_interaction_audio_observer(&self,
        service: Arc<dyn ContentObserverServiceEndpoint>, observer: Arc<dyn ContentObserverTransport>,
        context_user: i32, target_sdk: i32) -> Result<Option<ContentObserverRegistration>, ContentError> {
        self.client.resolver.register_content_observer(service,
            &ContentUri::parse("content://settings/global/receive_explicit_user_interaction_audio_enabled")?,
            false, observer, context_user, target_sdk)
    }

    /// Settings.Global.getInt(RECEIVE_EXPLICIT_USER_INTERACTION_AUDIO_ENABLED, 1) == 1.
    /// Read on every microphone restriction update, including when privacy is disabled.
    pub fn explicit_user_interaction_audio_allowed(&self) -> Result<bool, ContentError> {
        self.client.read_name_value_typed(CALL_GET_GLOBAL,
            "receive_explicit_user_interaction_audio_enabled", SYSTEM_USER_ID)
            .map(|value| value.and_then(|value| native_decimal_parse::i32_from_utf16(
                &value.to_utf16_vec())).unwrap_or(1) == 1)
    }
}

/// The one Global read made by UsageStatsService during phase 500.
#[derive(Clone)]
pub struct NativeUsageStatsSettingsClient { client: Arc<NativeSystemServerSettingsClient> }
impl NativeUsageStatsSettingsClient {
    /// Settings.Global.getInt(APP_TIME_LIMIT_USAGE_SOURCE, USAGE_SOURCE_TASK_ROOT_ACTIVITY).
    pub fn usage_source(&self) -> Result<i32, String> {
        self.client.read_name_value(CALL_GET_GLOBAL, "app_time_limit_usage_source", SYSTEM_USER_ID)
            .map(|value| value.and_then(|value| native_decimal_parse::i32_from_utf16(
                &value.to_utf16_vec())).unwrap_or(2))
    }
}

impl NativeTareSettingsClient {
    /// Settings.Global.getInt(ENABLE_TARE, default), using the shared system-server holder.
    pub fn enabled_mode(&self, default: i32) -> Result<i32, String> {
        self.client.read_name_value(CALL_GET_GLOBAL, "enable_tare", SYSTEM_USER_ID)
            .map(|value| value.and_then(|value| native_decimal_parse::i32_from_utf16(
                &value.to_utf16_vec())).unwrap_or(default))
    }

    pub fn register_enable_observer(&self, service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>, target_sdk: i32)
        -> Result<ContentObserverRegistration, String> {
        self.register_observer(service, observer, "enable_tare", target_sdk)
    }

    pub fn register_alarm_constants_observer(&self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>, target_sdk: i32)
        -> Result<ContentObserverRegistration, String> {
        self.register_observer(service, observer, "tare_alarm_manager_constants", target_sdk)
    }

    pub fn register_job_constants_observer(&self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>, target_sdk: i32)
        -> Result<ContentObserverRegistration, String> {
        self.register_observer(service, observer, "tare_job_scheduler_constants", target_sdk)
    }

    fn register_observer(&self, service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>, name: &str, target_sdk: i32)
        -> Result<ContentObserverRegistration, String> {
        let uri = ContentUri::parse(format!("content://settings/global/{name}"))
            .map_err(|error| format!("parsing TARE Global URI: {error}"))?;
        self.client.resolver.register_content_observer(service, &uri, false, observer,
            SYSTEM_USER_ID, target_sdk)
            .map_err(|error| format!("registering TARE Global observer: {error}"))?
            .ok_or_else(|| format!("ContentService ignored TARE {name} observer"))
    }
}

/// Binds the narrow D01-D03 key sets to one real system_server ContentResolver.
///
/// The resolver must carry the framework system context attribution. Accepting an arbitrary
/// package, UID, user, or attribution tag here would let Integration accidentally perform these
/// privileged reads with a fabricated caller, so every mismatch fails before an attachment is
/// returned.
pub fn attach_d01_d03_settings_consumers(
    resolver: NativeContentResolver,
) -> Result<NativeD01D03SettingsConsumerAttachments, String> {
    let attribution = resolver.attribution();
    if attribution.calling_pid <= 0
        || attribution.calling_uid != SYSTEM_UID
        || attribution.calling_package != SYSTEM_PACKAGE
        || attribution.attribution_tag.is_some()
    {
        return Err(
            "D01-D03 Settings clients require the untagged android/system_server attribution"
                .to_owned(),
        );
    }
    let client = Arc::new(NativeSystemServerSettingsClient { resolver });
    Ok(NativeD01D03SettingsConsumerAttachments {
        recoverable_key_store: NativeRecoverableKeyStoreSettingsClient { client: client.clone() },
        lock_settings: NativeLockSettingsSettingsClient { client: client.clone() },
        role_legacy_secure_settings: NativeRoleLegacySecureSettingsClient {
            client: client.clone(),
        },
        package_apk_verifier: NativePackageApkVerifierSettingsClient {
            client: client.clone(),
        },
        app_integrity: NativeAppIntegritySettingsClient {
            client: client.clone(),
        },
        package_installer_install_volume: NativePackageInstallerInstallVolumeSettingsClient {
            client: client.clone(),
        },
        storage_low_full_reserve: NativeStorageLowFullReserveSettingsClient {
            client: client.clone(),
        },
        device_policy_setup: NativeDevicePolicySetupSettingsClient {
            client: client.clone(),
        },
        app_ops_global: NativeAppOpsGlobalSettingsClient {
            client: client.clone(),
        },
        binder_calls_stats: NativeBinderCallsStatsSettingsClient {
            client: client.clone(),
        },
        broadcast: NativeBroadcastSettingsClient { client: client.clone() },
        adb: NativeAdbGlobalSettingsClient {
            client: client.clone(),
        },
        battery: NativeBatteryGlobalSettingsClient {
            client: client.clone(),
        },
        battery_stats: NativeBatteryStatsGlobalSettingsClient {
            client: client.clone(),
        },
        dropbox: NativeDropBoxSettingsClient { client },
    })
}

impl NativeSystemServerSettingsClient {
    /// Borrows the same Context-owned resolver for ContentObserver registration.
    pub fn resolver(&self) -> &NativeContentResolver {
        &self.resolver
    }

    /// The original typed NameValueCache query for a selected Settings namespace.
    pub fn string_for_user(&self, namespace: SettingsNamespace, name: &str, user_id: i32)
        -> Result<Option<String>, ContentError> {
        self.read_name_value_typed(namespace.method(), name, user_id)
    }

    /// Settings.Global read with the existing system-service diagnostic carrier.
    pub fn global_string(&self, name: &str) -> Result<Option<String>, String> {
        self.read_name_value(CALL_GET_GLOBAL, name, SYSTEM_USER_ID)
    }

    /// Settings.Secure read with the existing system-service diagnostic carrier.
    pub fn secure_for_user(&self, name: &str, user_id: u32) -> Result<Option<String>, String> {
        let user_id = i32::try_from(user_id)
            .map_err(|_| format!("Settings.Secure user {user_id} exceeds Android's i32 range"))?;
        self.read_name_value(CALL_GET_SECURE, name, user_id)
    }

    fn provider_typed(&self, method: &str) -> Result<ProviderLeaseClient, ContentError> {
        let table = match method {
            CALL_GET_GLOBAL => name_value_cache::GLOBAL,
            CALL_GET_SECURE => name_value_cache::SECURE,
            CALL_GET_SYSTEM => name_value_cache::SYSTEM,
            _ => return Err(ContentError::Operation("unsupported Settings table".to_owned())),
        };
        let resolver = unsafe { ContentResolverClient::from_owned(
            self.resolver.clone().into_c_reference()) };
        name_value_cache::provider(&resolver, table, SYSTEM_USER_ID)
    }

    fn read_name_value(
        &self,
        method: &str,
        name: &str,
        requested_user_id: i32,
    ) -> Result<Option<String>, String> {
        self.read_name_value_typed(method, name, requested_user_id)
            .map_err(|error| settings_error("read", method, name, error))
    }

    fn read_name_value_typed(&self, method: &str, name: &str, requested_user_id: i32)
        -> Result<Option<String>, ContentError> {
        if name.is_empty() || name.as_bytes().contains(&0) {
            return Err(ContentError::Operation("invalid typed SettingsProvider read".to_owned()));
        }
        let provider = self.provider_typed(method)?;
        let mut arguments = BTreeMap::new();
        // Original self-user reads send an empty Bundle, not an explicit _user override.
        if requested_user_id != SYSTEM_USER_ID {
            arguments.insert(
                ARG_USER.to_owned(),
                ContentValue::Integer(i64::from(requested_user_id)),
            );
        }
        let call = ContentCall {
            authority: SETTINGS_AUTHORITY.to_owned(),
            method: method.to_owned(),
            argument: Some(name.to_owned()),
            extras: Some(ContentArguments(arguments)),
        };
        let result = {
            let _identity = (BinderTransactionContext::capture().calling_uid() != SYSTEM_UID)
                .then(BinderCallingIdentity::clear);
            provider.call(self.resolver.attribution(), &call)
        };
        match result {
            Ok(Some(result)) => {
                // A non-null result with no value is the ordinary nullable Settings value.
                return match result
                    .values
                    .and_then(|mut values| values.0.remove(ARG_VALUE))
                {
                    None | Some(ContentValue::Null) => Ok(None),
                    Some(ContentValue::String(value)) => Ok(Some(value)),
                    Some(_) => Err(ContentError::Operation(format!(
                        "SettingsProvider returned a non-string value for {method}/{name}"
                    ))),
                };
            }
            Ok(None) => {}
            Err(error) if error.is_provider_remote_exception() => {}
            Err(error) => return Err(error),
        }
        // NameValueCache's query fallback uses this same provider and its table URI. In
        // particular it does not reacquire a dead provider or repeat the fast call.
        let table = match method { CALL_GET_GLOBAL => "global", CALL_GET_SYSTEM => "system", _ => "secure" };
        let query = ContentQuery {
            uri: ContentUri::parse(format!("content://settings/{table}"))?,
            projection: Some(vec![ARG_VALUE.to_owned()]),
            arguments: ContentArguments::sql_query(Some("name=?"),
                Some(&[Some(name.to_utf16_vec())]), None),
        };
        let result = {
            let _identity = (BinderTransactionContext::capture().calling_uid() != SYSTEM_UID)
                .then(BinderCallingIdentity::clear);
            provider.query(self.resolver.attribution(), &query)
        };
        match result {
            Ok(None) => {
                log::warn!(target: "Settings", "Can't get key {name} from content://settings/{table}");
                Ok(None)
            }
            Err(error) if error.is_provider_remote_exception() => {
                Self::log_failed_settings_operation(
                    format!("Can't get key {name} from content://settings/{table}"), error)?;
                Ok(None)
            }
            Ok(Some(result)) => match result.rows.first().and_then(|row| row.first()) {
                None | Some(ContentValue::Null) => Ok(None),
                Some(ContentValue::String(value)) => Ok(Some(value.clone())),
                Some(_) => Err(ContentError::Operation(format!(
                    "SettingsProvider query returned a non-string value for {method}/{name}"
                ))),
            },
            Err(error) => Err(error),
        }
    }

    /// Settings.Global.putInt through the same provider holder.
    pub fn write_global_int(&self, name: &str, value: i32) -> Result<bool, ContentError> {
        self.write_global_string(name, &value.to_string())
    }

    fn write_global_string(&self, name: &str, value: &str) -> Result<bool, ContentError> {
        if name.is_empty() || name.as_bytes().contains(&0) {
            return Err(ContentError::Operation(
                "invalid typed SettingsProvider write".to_owned(),
            ));
        }
        let call = ContentCall {
            authority: SETTINGS_AUTHORITY.to_owned(),
            method: CALL_PUT_GLOBAL.to_owned(),
            argument: Some(name.to_owned()),
            // NameValueCache.putStringForUser always sends the concrete resolver user, including
            // a same-user system write.
            extras: Some(ContentArguments(BTreeMap::from([
                (
                    ARG_USER.to_owned(),
                    ContentValue::Integer(i64::from(SYSTEM_USER_ID)),
                ),
                (ARG_VALUE.to_owned(), ContentValue::String(value.to_owned())),
            ]))),
        };
        let result = self.provider_typed(CALL_GET_GLOBAL).and_then(|provider|
            provider.call(self.resolver.attribution(), &call));
        match result {
            Ok(_) => Ok(true),
            // Settings.NameValueCache converts only the transport RemoteException to false.
            Err(error) if error.is_provider_remote_exception() => {
                Self::log_failed_write("global", name, error)?;
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }

    fn write_secure_string_for_user(&self, name: &str, value: &str, user_id: i32)
        -> Result<bool, ContentError> {
        self.write_secure_nullable_string_for_user(name, Some(value), user_id)
    }

    fn write_secure_nullable_string_for_user(&self, name: &str, value: Option<&str>, user_id: i32)
        -> Result<bool, ContentError> {
        if name.is_empty() || name.as_bytes().contains(&0) {
            return Err(ContentError::Operation(
                "invalid typed SettingsProvider write".to_owned(),
            ));
        }
        let call = ContentCall {
            authority: SETTINGS_AUTHORITY.to_owned(),
            method: CALL_PUT_SECURE.to_owned(),
            argument: Some(name.to_owned()),
            extras: Some(ContentArguments(BTreeMap::from([
                (ARG_USER.to_owned(), ContentValue::Integer(i64::from(user_id))),
                (ARG_VALUE.to_owned(), match value {
                    Some(value) => ContentValue::String(value.to_owned()),
                    None => ContentValue::Null,
                }),
            ]))),
        };
        // NameValueCache.putStringForUser does not clear Binder identity. Its read path's
        // system-server workaround must not be applied to a write's permission boundary.
        let result = self.provider_typed(CALL_GET_SECURE).and_then(|provider|
            provider.call(self.resolver.attribution(), &call));
        match result {
            Ok(_) => Ok(true),
            Err(error) if error.is_provider_remote_exception() => {
                Self::log_failed_write("secure", name, error)?;
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }

    fn log_failed_write(table: &str, name: &str, error: ContentError) -> Result<(), ContentError> {
        Self::log_failed_settings_operation(
            format!("Can't set key {name} in content://settings/{table}"), error)
    }

    fn log_failed_settings_operation(message: String, error: ContentError) -> Result<(), ContentError> {
        logging::failed_operation(message, error)
    }

    fn write_system_string_for_user(&self, name: &str, value: &str, user_id: i32)
        -> Result<bool, ContentError> {
        if name.is_empty() || name.as_bytes().contains(&0) {
            return Err(ContentError::Operation(
                "invalid typed SettingsProvider write".to_owned(),
            ));
        }
        let call = ContentCall {
            authority: SETTINGS_AUTHORITY.to_owned(),
            method: CALL_PUT_SYSTEM.to_owned(),
            argument: Some(name.to_owned()),
            extras: Some(ContentArguments(BTreeMap::from([
                (ARG_USER.to_owned(), ContentValue::Integer(i64::from(user_id))),
                (ARG_VALUE.to_owned(), ContentValue::String(value.to_owned())),
            ]))),
        };
        let result = self.provider_typed(CALL_GET_SYSTEM).and_then(|provider|
            provider.call(self.resolver.attribution(), &call));
        match result {
            Ok(_) => Ok(true),
            Err(error) if error.is_provider_remote_exception() => {
                Self::log_failed_write("system", name, error)?;
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }
}

impl NativeRoleLegacySecureSettingsClient {
    pub fn assistant(&self, user_id: u32) -> Result<Option<String>, String> {
        self.client.secure_for_user(SECURE_ASSISTANT, user_id)
    }

    pub fn dialer_default_application(&self, user_id: u32) -> Result<Option<String>, String> {
        self.client
            .secure_for_user(SECURE_DIALER_DEFAULT_APPLICATION, user_id)
    }

    pub fn sms_default_application(&self, user_id: u32) -> Result<Option<String>, String> {
        self.client
            .secure_for_user(SECURE_SMS_DEFAULT_APPLICATION, user_id)
    }

    pub fn emergency_assistance_application(&self, user_id: u32) -> Result<Option<String>, String> {
        self.client
            .secure_for_user(SECURE_EMERGENCY_ASSISTANCE_APPLICATION, user_id)
    }
}

impl NativePackageApkVerifierSettingsClient {
    pub fn verification_timeout_millis(&self) -> Result<i64, String> {
        self.global_long(
            GLOBAL_PACKAGE_VERIFIER_TIMEOUT,
            DEFAULT_PACKAGE_VERIFIER_TIMEOUT_MILLIS,
        )
    }

    pub fn streaming_verification_timeout_millis(&self) -> Result<i64, String> {
        self.global_long(
            GLOBAL_PACKAGE_STREAMING_VERIFIER_TIMEOUT,
            DEFAULT_PACKAGE_STREAMING_VERIFIER_TIMEOUT_MILLIS,
        )
    }

    pub fn default_verification_response(&self) -> Result<i32, String> {
        self.global_int(
            GLOBAL_PACKAGE_VERIFIER_DEFAULT_RESPONSE,
            DEFAULT_PACKAGE_VERIFIER_RESPONSE,
        )
    }

    pub fn include_adb_verification(&self) -> Result<bool, String> {
        self.global_int(GLOBAL_PACKAGE_VERIFIER_INCLUDE_ADB, 1)
            .map(|value| value != 0)
    }

    fn global_int(&self, name: &str, default_value: i32) -> Result<i32, String> {
        self.client
            .read_name_value(CALL_GET_GLOBAL, name, SYSTEM_USER_ID)
            .map(|value| {
                value
                    .and_then(|value| value.parse::<i32>().ok())
                    .unwrap_or(default_value)
            })
    }

    fn global_long(&self, name: &str, default_value: i64) -> Result<i64, String> {
        self.client
            .read_name_value(CALL_GET_GLOBAL, name, SYSTEM_USER_ID)
            .map(|value| {
                value
                    .and_then(|value| value.parse::<i64>().ok())
                    .unwrap_or(default_value)
            })
    }
}

impl NativeAppIntegritySettingsClient {
    /// API-34 `Settings.Global.APP_INTEGRITY_VERIFICATION_TIMEOUT`, including the exact
    /// `Settings.Global.getLong(..., 30_000)` malformed/missing-value default. Package retains
    /// ownership of the subsequent lower-bound clamp.
    pub fn verification_timeout_millis(&self) -> Result<i64, String> {
        self.client
            .read_name_value(
                CALL_GET_GLOBAL,
                GLOBAL_APP_INTEGRITY_VERIFICATION_TIMEOUT,
                SYSTEM_USER_ID,
            )
            .map(|value| {
                value
                    .and_then(|value| value.parse::<i64>().ok())
                    .unwrap_or(DEFAULT_APP_INTEGRITY_VERIFICATION_TIMEOUT_MILLIS)
            })
    }

    /// API-34 `Settings.Global.INTEGRITY_CHECK_INCLUDES_RULE_PROVIDER == 1`. Values other than
    /// the exact integer one, including malformed and missing values, are false.
    pub fn check_includes_rule_provider(&self) -> Result<bool, String> {
        self.client
            .read_name_value(
                CALL_GET_GLOBAL,
                GLOBAL_INTEGRITY_CHECK_INCLUDES_RULE_PROVIDER,
                SYSTEM_USER_ID,
            )
            .map(|value| {
                value
                    .and_then(|value| value.parse::<i32>().ok())
                    .unwrap_or(0)
                    == 1
            })
    }
}

impl NativePackageInstallerInstallVolumeSettingsClient {
    pub fn force_allow_on_external(&self) -> Result<bool, String> {
        self.client
            .read_name_value(
                CALL_GET_GLOBAL,
                GLOBAL_FORCE_ALLOW_ON_EXTERNAL,
                SYSTEM_USER_ID,
            )
            .map(|value| {
                value
                    .and_then(|value| value.parse::<i32>().ok())
                    .unwrap_or(0)
                    != 0
            })
    }
}

impl NativeStorageLowFullReserveSettingsClient {
    pub fn storage_threshold_percentage(&self) -> Result<i32, String> {
        self.global_int(
            GLOBAL_SYS_STORAGE_THRESHOLD_PERCENTAGE,
            DEFAULT_STORAGE_THRESHOLD_PERCENTAGE,
        )
    }

    pub fn storage_threshold_max_bytes(&self) -> Result<i64, String> {
        self.global_long(
            GLOBAL_SYS_STORAGE_THRESHOLD_MAX_BYTES,
            DEFAULT_STORAGE_THRESHOLD_MAX_BYTES,
        )
    }

    pub fn storage_full_threshold_bytes(&self) -> Result<i64, String> {
        self.global_long(
            GLOBAL_SYS_STORAGE_FULL_THRESHOLD_BYTES,
            DEFAULT_STORAGE_FULL_THRESHOLD_BYTES,
        )
    }

    fn global_int(&self, name: &str, default_value: i32) -> Result<i32, String> {
        self.client
            .read_name_value(CALL_GET_GLOBAL, name, SYSTEM_USER_ID)
            .map(|value| {
                value
                    .and_then(|value| value.parse::<i32>().ok())
                    .unwrap_or(default_value)
            })
    }

    fn global_long(&self, name: &str, default_value: i64) -> Result<i64, String> {
        self.client
            .read_name_value(CALL_GET_GLOBAL, name, SYSTEM_USER_ID)
            .map(|value| {
                value
                    .and_then(|value| value.parse::<i64>().ok())
                    .unwrap_or(default_value)
            })
    }
}

impl NativeDevicePolicySetupSettingsClient {
    /// Retains DPMS's own Context resolver; shared Settings table holders stay in their owner.
    pub fn from_resolver(resolver: NativeContentResolver) -> Result<Self, ContentError> {
        Ok(Self { client: device_policy_settings_client(resolver)? })
    }

    /// API-34 `Settings.Secure.getIntForUser(USER_SETUP_COMPLETE, 0, userId) != 0`.
    pub fn user_setup_complete(&self, user_id: u32) -> Result<bool, String> {
        self.client
            .secure_for_user(SECURE_USER_SETUP_COMPLETE, user_id)
            .map(|value| {
                value
                    .and_then(|value| value.parse::<i32>().ok())
                    .unwrap_or(0)
                    != 0
            })
    }
}

impl NativeBinderCallsStatsSettingsClient {
    /// Settings.Global.getString for the fixed BinderCallsStats key, through the same holder.
    pub fn get(&self) -> Result<Option<String>, String> {
        self.client
            .read_name_value(CALL_GET_GLOBAL, GLOBAL_BINDER_CALLS_STATS, SYSTEM_USER_ID)
    }

    /// Register before the service's initial get, without observing descendant URIs. The service
    /// owns the returned registration and unregisters it when its SettingsObserver is released.
    pub fn register_observer(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        target_sdk: i32,
    ) -> Result<ContentObserverRegistration, String> {
        let uri = ContentUri::parse(GLOBAL_BINDER_CALLS_STATS_URI)
            .map_err(|error| format!("parsing BinderCallsStats Settings URI: {error}"))?;
        self.client
            .resolver
            .register_content_observer(service, &uri, false, observer, SYSTEM_USER_ID, target_sdk)
            .map_err(|error| format!("registering BinderCallsStats Settings observer: {error}"))?
            .ok_or_else(|| "ContentService ignored BinderCallsStats Settings observer".to_owned())
    }
}

impl NativeBroadcastSettingsClient {
    pub fn foreground_constants(&self) -> Result<Option<String>, String> {
        self.client
            .read_name_value(CALL_GET_GLOBAL, GLOBAL_BROADCAST_FG_CONSTANTS, SYSTEM_USER_ID)
    }

    pub fn background_constants(&self) -> Result<Option<String>, String> {
        self.client
            .read_name_value(CALL_GET_GLOBAL, GLOBAL_BROADCAST_BG_CONSTANTS, SYSTEM_USER_ID)
    }

    pub fn register_foreground_observer(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        target_sdk: i32,
    ) -> Result<ContentObserverRegistration, String> {
        self.register_observer(service, observer, GLOBAL_BROADCAST_FG_CONSTANTS_URI, target_sdk)
    }

    pub fn register_background_observer(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        target_sdk: i32,
    ) -> Result<ContentObserverRegistration, String> {
        self.register_observer(service, observer, GLOBAL_BROADCAST_BG_CONSTANTS_URI, target_sdk)
    }

    fn register_observer(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        encoded_uri: &str,
        target_sdk: i32,
    ) -> Result<ContentObserverRegistration, String> {
        let uri = ContentUri::parse(encoded_uri)
            .map_err(|error| format!("parsing BroadcastConstants URI: {error}"))?;
        self.client
            .resolver
            .register_content_observer(service, &uri, false, observer, SYSTEM_USER_ID, target_sdk)
            .map_err(|error| format!("registering BroadcastConstants observer: {error}"))?
            .ok_or_else(|| "ContentService ignored BroadcastConstants observer".to_owned())
    }
}

impl NativeAdbGlobalSettingsClient {
    /// PreRebootLogger's exact `Settings.Global.getInt(ADB_ENABLED, 0) == 1` test.
    /// This intentionally differs from AdbService's `> 0` enabled interpretation.
    pub fn pre_reboot_logging_enabled(&self) -> Result<bool, String> {
        self.client
            .read_name_value(CALL_GET_GLOBAL, GLOBAL_ADB_ENABLED, SYSTEM_USER_ID)
            .map(|value| value.and_then(|value| native_decimal_parse::i32_from_utf16(
                &value.to_utf16_vec())).unwrap_or(0) == 1)
    }

    /// `Settings.Global.getInt(ADB_ENABLED, 0) > 0`.
    pub fn usb_enabled(&self) -> Result<bool, String> {
        self.global_enabled(GLOBAL_ADB_ENABLED)
    }

    /// `Settings.Global.getInt(ADB_WIFI_ENABLED, 0) > 0`.
    pub fn wifi_enabled(&self) -> Result<bool, String> {
        self.global_enabled(GLOBAL_ADB_WIFI_ENABLED)
    }

    /// `Settings.Global.putInt(ADB_ENABLED, value)`. A dead provider returns false like
    /// NameValueCache; permission and other provider failures remain distinguishable errors.
    pub fn put_usb_enabled(&self, enabled: bool) -> Result<bool, ContentError> {
        self.client
            .write_global_int(GLOBAL_ADB_ENABLED, i32::from(enabled))
    }

    /// `Settings.Global.putInt(ADB_WIFI_ENABLED, value)` with the same result semantics.
    pub fn put_wifi_enabled(&self, enabled: bool) -> Result<bool, ContentError> {
        self.client
            .write_global_int(GLOBAL_ADB_WIFI_ENABLED, i32::from(enabled))
    }

    /// `Settings.Global.getLong(ADB_ALLOWED_CONNECTION_TIME, 604800000)`.
    pub fn allowed_connection_time_millis(&self) -> Result<i64, String> {
        self.client
            .read_name_value(
                CALL_GET_GLOBAL,
                GLOBAL_ADB_ALLOWED_CONNECTION_TIME,
                SYSTEM_USER_ID,
            )
            .map(|value| {
                value
                    .and_then(|value| value.parse::<i64>().ok())
                    .unwrap_or(DEFAULT_ADB_ALLOWED_CONNECTION_TIME_MILLIS)
            })
    }

    /// `Settings.Global.getInt(ADB_DISCONNECT_SESSIONS_ON_REVOKE, 1) == 1`.
    pub fn disconnect_sessions_on_revoke(&self) -> Result<bool, String> {
        self.client
            .read_name_value(
                CALL_GET_GLOBAL,
                GLOBAL_ADB_DISCONNECT_SESSIONS_ON_REVOKE,
                SYSTEM_USER_ID,
            )
            .map(|value| {
                value
                    .and_then(|value| value.parse::<i32>().ok())
                    .unwrap_or(1)
                    == 1
            })
    }

    /// Registers the original non-descendant, system-user ADB USB setting observer.
    pub fn register_usb_observer(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        target_sdk: i32,
    ) -> Result<ContentObserverRegistration, String> {
        self.register_observer(service, observer, GLOBAL_ADB_ENABLED_URI, target_sdk)
    }

    /// Registers the original non-descendant, system-user ADB Wi-Fi setting observer.
    pub fn register_wifi_observer(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        target_sdk: i32,
    ) -> Result<ContentObserverRegistration, String> {
        self.register_observer(
            service,
            observer,
            GLOBAL_ADB_WIFI_ENABLED_URI,
            target_sdk,
        )
    }

    /// Registers AdbDebuggingManager's original auth-time observer on its own Handler transport.
    pub fn register_allowed_connection_time_observer(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        target_sdk: i32,
    ) -> Result<ContentObserverRegistration, String> {
        self.register_observer(
            service,
            observer,
            GLOBAL_ADB_ALLOWED_CONNECTION_TIME_URI,
            target_sdk,
        )
    }

    fn global_enabled(&self, name: &str) -> Result<bool, String> {
        self.client
            .read_name_value(CALL_GET_GLOBAL, name, SYSTEM_USER_ID)
            .map(|value| {
                value
                    .and_then(|value| value.parse::<i32>().ok())
                    .unwrap_or(0)
                    > 0
            })
    }

    fn register_observer(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        encoded_uri: &str,
        target_sdk: i32,
    ) -> Result<ContentObserverRegistration, String> {
        let uri = ContentUri::parse(encoded_uri)
            .map_err(|error| format!("parsing AdbService Settings URI: {error}"))?;
        self.client
            .resolver
            .register_content_observer(
                service,
                &uri,
                false,
                observer,
                SYSTEM_USER_ID,
                target_sdk,
            )
            .map_err(|error| format!("registering AdbService observer for {encoded_uri}: {error}"))?
            .ok_or_else(|| {
                format!("ContentService ignored AdbService observer for {encoded_uri}")
            })
    }
}

impl NativeBatteryGlobalSettingsClient {
    /// API-34 `Settings.Global.getInt(LOW_POWER_MODE_TRIGGER_LEVEL, default_value)`.
    pub fn low_power_mode_trigger_level(&self, default_value: i32) -> Result<i32, String> {
        self.client
            .read_name_value(
                CALL_GET_GLOBAL,
                GLOBAL_LOW_POWER_MODE_TRIGGER_LEVEL,
                SYSTEM_USER_ID,
            )
            .map(|value| {
                value
                    .and_then(|value| value.parse::<i32>().ok())
                    .unwrap_or(default_value)
            })
    }

    /// Registers the original USER_ALL, non-descendant observer before BatteryService's read.
    pub fn register_observer(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        target_sdk: i32,
    ) -> Result<ContentObserverRegistration, String> {
        let uri = ContentUri::parse(GLOBAL_LOW_POWER_MODE_TRIGGER_LEVEL_URI)
            .map_err(|error| format!("parsing Battery Settings URI: {error}"))?;
        self.client
            .resolver
            .register_content_observer(service, &uri, false, observer, USER_ALL, target_sdk)
            .map_err(|error| format!("registering Battery Settings observer: {error}"))?
            .ok_or_else(|| "ContentService ignored Battery Settings observer".to_owned())
    }
}

impl NativeBatteryStatsGlobalSettingsClient {
    /// Settings.Global.getString(BATTERY_STATS_CONSTANTS); KeyValueListParser remains BSS-owned.
    pub fn constants(&self) -> Result<Option<String>, String> {
        self.client.read_name_value(
            CALL_GET_GLOBAL,
            GLOBAL_BATTERY_STATS_CONSTANTS,
            SYSTEM_USER_ID,
        )
    }

    /// Settings.Global.getInt(BATTERY_CHARGING_STATE_UPDATE_DELAY, -1).
    pub fn charging_state_update_delay(&self) -> Result<i32, String> {
        self.client
            .read_name_value(
                CALL_GET_GLOBAL,
                GLOBAL_BATTERY_CHARGING_STATE_UPDATE_DELAY,
                SYSTEM_USER_ID,
            )
            .map(|value| value.and_then(|value| value.parse().ok()).unwrap_or(-1))
    }

    pub fn register_constants_observer(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        target_sdk: i32,
    ) -> Result<ContentObserverRegistration, String> {
        self.register_observer(
            service,
            observer,
            GLOBAL_BATTERY_STATS_CONSTANTS_URI,
            target_sdk,
        )
    }

    pub fn register_charging_delay_observer(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        target_sdk: i32,
    ) -> Result<ContentObserverRegistration, String> {
        self.register_observer(
            service,
            observer,
            GLOBAL_BATTERY_CHARGING_STATE_UPDATE_DELAY_URI,
            target_sdk,
        )
    }

    fn register_observer(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        encoded_uri: &str,
        target_sdk: i32,
    ) -> Result<ContentObserverRegistration, String> {
        let uri = ContentUri::parse(encoded_uri)
            .map_err(|error| format!("parsing BatteryStats Settings URI: {error}"))?;
        self.client
            .resolver
            .register_content_observer(service, &uri, false, observer, SYSTEM_USER_ID, target_sdk)
            .map_err(|error| format!("registering BatteryStats Settings observer: {error}"))?
            .ok_or_else(|| "ContentService ignored BatteryStats Settings observer".to_owned())
    }
}

impl NativeAppOpsGlobalSettingsClient {
    pub fn app_ops_constants(&self) -> Result<Option<String>, String> {
        self.client
            .read_name_value(CALL_GET_GLOBAL, GLOBAL_APP_OPS_CONSTANTS, SYSTEM_USER_ID)
    }

    pub fn appop_history_parameters(&self) -> Result<Option<String>, String> {
        self.client.read_name_value(
            CALL_GET_GLOBAL,
            GLOBAL_APPOP_HISTORY_PARAMETERS,
            SYSTEM_USER_ID,
        )
    }

    pub fn register_app_ops_constants_observer(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        target_sdk: i32,
    ) -> Result<ContentObserverRegistration, String> {
        self.register_observer(service, observer, GLOBAL_APP_OPS_CONSTANTS_URI, target_sdk)
    }

    pub fn register_appop_history_parameters_observer(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        target_sdk: i32,
    ) -> Result<ContentObserverRegistration, String> {
        self.register_observer(
            service,
            observer,
            GLOBAL_APPOP_HISTORY_PARAMETERS_URI,
            target_sdk,
        )
    }

    fn register_observer(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        encoded_uri: &str,
        target_sdk: i32,
    ) -> Result<ContentObserverRegistration, String> {
        let uri = ContentUri::parse(encoded_uri)
            .map_err(|error| format!("parsing AppOps Settings URI: {error}"))?;
        self.client
            .resolver
            .register_content_observer(service, &uri, false, observer, SYSTEM_USER_ID, target_sdk)
            .map_err(|error| format!("registering AppOps observer for {encoded_uri}: {error}"))?
            .ok_or_else(|| format!("ContentService ignored AppOps observer for {encoded_uri}"))
    }
}

fn settings_error(phase: &str, method: &str, name: &str, error: ContentError) -> String {
    format!("SettingsProvider {phase} failed for {method}/{name}: {error}")
}
