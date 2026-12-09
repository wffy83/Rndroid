// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 SettingsProvider legacy SQLite bootstrap boundary.
//!
//! The system user's DatabaseHelper and UpgradeController share the original SettingsState
//! records. An unfinished upgrade retains the original database and version markers.

#[cfg(not(target_os = "android"))]
use native_atomic_file::{atomic_file_exists, start_atomic_write, finish_atomic_write,
    fail_atomic_write};
#[cfg(target_os = "android")]
use native_atomic_file_sdk::atomic_file_exists;
#[cfg(target_os = "android")]
use native_file_output_stream_sdk::ScopedOutput;
use super::{SettingsIdentifierCryptoAuthority, SettingsStateBootstrapAuthority, SettingsDocument,
    JavaString, SettingRecord, ParseFailure, CURRENT_SETTINGS_VERSION, SETTINGS_FILE_SSAID,
    binary_xml_default, parse_settings_document, persist_state_file, read_atomic_bytes,
    settings_state_atomic_file};
use super::upgrade_controller::{upgrade_system_user, UpgradeEnvironment};
use rusqlite::Connection;
use std::fmt;
#[cfg(test)]
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const DATABASE_VERSION: i32 = 118;
const SYSTEM_PACKAGE_NAME: &str = "android";
const SETTINGS_FILE_SYSTEM: &str = "settings_system.xml";
const SETTINGS_FILE_SECURE: &str = "settings_secure.xml";
const SETTINGS_FILE_GLOBAL: &str = "settings_global.xml";
const DATABASE_CREATION_BUILDID: &str = "database_creation_buildid";
const ANDROID_ID: &str = "android_id";

pub(super) mod ids { include!(concat!(env!("OUT_DIR"), "/settings_database_resource_ids.rs")); }
pub(super) mod framework_ids { include!(concat!(env!("OUT_DIR"), "/settings_database_framework_ids.rs")); }
#[path = "bootstrap_bookmarks.rs"]
mod bookmarks;

/// Deterministic bootstrap failure. No failure path removes or renames the legacy database.
#[derive(Debug)]
pub enum SettingsBootstrapError {
    /// Original Context operation failure, including its typed Throwable lease.
    Original(native_handler_runtime::CallbackFailure),
    /// No XML marker and no legacy database exist, so first-boot defaults are required.
    FirstBootDefaultsUnavailable {
        /// User requiring SettingsProvider resource initialization.
        user_id: u32,
    },
    /// An original resource/shared-state default could not be obtained.
    DefaultInput {
        /// Original dependency diagnostic; never replaced with a synthetic setting value.
        detail: String,
    },
    /// DatabaseHelper's historical 1→118 upgrade has not run.
    LegacyDatabaseUpgradeUnavailable {
        /// Legacy database.
        path: PathBuf,
        /// SQLite `user_version` found on disk.
        found: i32,
    },
    /// XML is staged at an old version, but the exact UpgradeController effect is unavailable.
    UpgradeDependencyUnavailable {
        /// User whose state must be upgraded.
        user_id: u32,
        /// First pending SettingsProvider version.
        from_version: i32,
        /// Exact external dependency class required by the next AOSP step.
        dependency: &'static str,
    },
    /// SQLite schema or query failed.
    Database {
        /// Database path.
        path: PathBuf,
        /// SQLite diagnostic.
        detail: String,
    },
    /// Atomic XML persistence failed.
    Io {
        /// Operation.
        operation: &'static str,
        /// Affected path.
        path: PathBuf,
        /// Filesystem error.
        source: io::Error,
    },
    /// A legacy TEXT value cannot be represented by API-34's pre-v121 XML encoding.
    InvalidLegacyText {
        /// Table containing the value.
        table: &'static str,
        /// Setting name when it was readable.
        name: String,
    },
    /// Secure random generation for a missing Android ID failed.
    Identifier {
        /// Platform cryptographic-authority diagnostic.
        detail: String,
    },
}

impl fmt::Display for SettingsBootstrapError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Original(error) => fmt::Display::fmt(error, formatter),
            Self::FirstBootDefaultsUnavailable { user_id } => write!(
                formatter,
                "user {user_id} requires DatabaseHelper.onCreate resource defaults"
            ),
            Self::DefaultInput { detail } => write!(formatter, "Settings default input: {detail}"),
            Self::LegacyDatabaseUpgradeUnavailable { path, found } => write!(
                formatter,
                "legacy Settings database {} is version {found}; DatabaseHelper 1→118 is required",
                path.display()
            ),
            Self::UpgradeDependencyUnavailable {
                user_id,
                from_version,
                dependency,
            } => write!(
                formatter,
                "user {user_id} SettingsState is version {from_version}; UpgradeController needs {dependency}"
            ),
            Self::Database { path, detail } => {
                write!(formatter, "legacy Settings database {}: {detail}", path.display())
            }
            Self::Io {
                operation,
                path,
                source,
            } => write!(formatter, "{operation} {}: {source}", path.display()),
            Self::InvalidLegacyText { table, name } => {
                write!(formatter, "legacy {table} setting {name:?} is not XML text")
            }
            Self::Identifier { detail } => {
                write!(formatter, "generate legacy Android ID: {detail}")
            }
        }
    }
}

impl std::error::Error for SettingsBootstrapError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Original(error) => Some(error), Self::Io { source, .. } => Some(source), _ => None }
    }
}
impl SettingsBootstrapError {
    /// Returns the original failure unchanged; native preparation diagnostics remain native.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        match self { Self::Original(error) => error,
            error => native_handler_runtime::CallbackFailure::new(error) }
    }
}

/// Typed accesses to the provider's actual retained Context Resources. Implementations must not
/// supply private default tables, bypass RROs or create a replacement AssetManager.
pub trait SettingsDatabaseResources: Send + Sync {
    /// Resources.getXml retains its original parser/cache and resource failure semantics.
    fn xml(&self, id: u32) -> Result<native_system_resources_client::XmlResourceParser, String>;
    /// Resources.getBoolean with its original type checking and failures.
    fn boolean(&self, id: u32) -> Result<bool, String>;
    /// Resources.getInteger with its original type checking and failures.
    fn integer(&self, id: u32) -> Result<i32, String>;
    /// Resources.getString, preserving the complete string.
    fn string(&self, id: u32) -> Result<String, String>;
    /// Resources.getStringArray, with None only for its original NotFoundException.
    fn optional_string_array(&self, id: u32) -> Result<Option<Vec<Option<String>>>, String>;
    /// Resources.getString(id, the original String argument), evaluated at the statement site.
    fn string_with_argument(&self, id: u32, argument: &str) -> Result<String, String>;
    /// Resources.getFraction with both original bases; conversion to text belongs to Settings.
    fn fraction(&self, id: u32, base: i32, parent_base: i32) -> Result<f32, String>;
}

/// The original TelephonyManager getter used by DatabaseHelper, not a Settings-owned counter.
pub trait SettingsDatabaseTelephony: Send + Sync {
    /// Uses the actual provider Context and original property/resource evaluation order.
    fn supported_modem_count(&self) -> Result<i32, String>;
}

/// Original ContextImpl database path, independent of Settings' XML data-root convention.
pub trait SettingsDatabaseContext: Send + Sync {
    /// Delegates getDatabasePath(name), including its original filesystem/policy effects.
    fn database_path(&self, name: &str) -> Result<PathBuf, native_handler_runtime::CallbackFailure>;
}

/// SettingsProvider-owned version-118 migration adapter.
pub struct NativeSettingsStateBootstrap {
    build_id: String,
    identifiers: Arc<dyn SettingsIdentifierCryptoAuthority>,
    resources: Arc<dyn SettingsDatabaseResources>,
    telephony: Arc<dyn SettingsDatabaseTelephony>,
    context: Arc<dyn SettingsDatabaseContext>,
    upgrade: Arc<dyn UpgradeEnvironment>,
}

impl NativeSettingsStateBootstrap {
    /// Original DatabaseHelper.onCreate: caller owns SQLiteOpenHelper's creation transaction.
    /// Dependency callbacks must be the live provider Context's PackageManager and Resources;
    /// no readiness is published here and database opening/versioning remains the caller's job.
    pub fn on_create(&self, database: &Connection, path: &Path, user_id: u32,
        activity_title: impl FnMut(&native_component_name_sdk::ComponentName) -> Result<Option<String>, String>,
        current_package_name: impl FnMut(&str) -> Result<String, String>)
        -> Result<(), SettingsBootstrapError> {
        database.execute_batch(
            "CREATE TABLE system (_id INTEGER PRIMARY KEY AUTOINCREMENT,\
             name TEXT UNIQUE ON CONFLICT REPLACE,value TEXT);\
             CREATE INDEX systemIndex1 ON system (name);\
             CREATE TABLE secure (_id INTEGER PRIMARY KEY AUTOINCREMENT,\
             name TEXT UNIQUE ON CONFLICT REPLACE,value TEXT);\
             CREATE INDEX secureIndex1 ON secure (name);"
        ).map_err(|error| database_error(path, error))?;
        if user_id == 0 {
            database.execute_batch(
                "CREATE TABLE global (_id INTEGER PRIMARY KEY AUTOINCREMENT,\
                 name TEXT UNIQUE ON CONFLICT REPLACE,value TEXT);\
                 CREATE INDEX globalIndex1 ON global (name);"
            ).map_err(|error| database_error(path, error))?;
        }
        database.execute_batch(
            "CREATE TABLE bluetooth_devices (_id INTEGER PRIMARY KEY,name TEXT,addr TEXT,\
             channel INTEGER,type INTEGER);\
             CREATE TABLE bookmarks (_id INTEGER PRIMARY KEY,title TEXT,folder TEXT,intent TEXT,\
             shortcut INTEGER,ordering INTEGER);\
             CREATE INDEX bookmarksIndex1 ON bookmarks (folder);\
             CREATE INDEX bookmarksIndex2 ON bookmarks (shortcut);"
        ).map_err(|error| database_error(path, error))?;
        self.load_bookmarks(database, path, activity_title, current_package_name)?;
        self.load_volume_levels(database, path)?;
        self.load_system_settings(database, path)?;
        self.load_secure_settings(database, path)?;
        if user_id == 0 { self.load_global_settings(database, path)?; }
        Ok(())
    }

    /// DatabaseHelper's preferred-network block: list first, modem count second, then
    /// per-slot fallback to the same RIL default field. Invalid entries are not discarded.
    pub fn load_preferred_network_mode(&self, statement: &mut rusqlite::Statement<'_>, path: &Path)
        -> Result<(), SettingsBootstrapError> {
        let defaults = native_telephony_properties::default_network()
            .map_err(|detail| SettingsBootstrapError::DefaultInput { detail })?;
        let count = self.telephony.supported_modem_count()
            .map_err(|detail| SettingsBootstrapError::DefaultInput { detail })?;
        let mut value = String::new();
        for phone in 0..count {
            let mode = match defaults.get(phone as usize).copied().flatten() {
                Some(value) => value,
                None => native_ril_constants_client::preferred_network_mode()
                    .map_err(|detail| SettingsBootstrapError::DefaultInput { detail })?,
            };
            if phone != 0 { value.push(','); }
            value.push_str(&mode.to_string());
        }
        Self::load_setting(statement, path, "preferred_network_mode", &value)
    }

    fn load_setting(statement: &mut rusqlite::Statement<'_>, path: &Path, key: &str,
        value: &str) -> Result<(), SettingsBootstrapError> {
        statement.execute([key, value]).map_err(|error| database_error(path, error))?;
        Ok(())
    }

    /// DatabaseHelper.loadBooleanSetting; absent or incorrectly typed resources are errors.
    pub fn load_boolean_setting(&self, statement: &mut rusqlite::Statement<'_>, path: &Path,
        key: &str, id: u32) -> Result<(), SettingsBootstrapError> {
        let value = self.resources.boolean(id)
            .map_err(|detail| SettingsBootstrapError::DefaultInput { detail })?;
        Self::load_setting(statement, path, key, if value { "1" } else { "0" })
    }

    /// DatabaseHelper.loadIntegerSetting, not locale-sensitive number formatting.
    pub fn load_integer_setting(&self, statement: &mut rusqlite::Statement<'_>, path: &Path,
        key: &str, id: u32) -> Result<(), SettingsBootstrapError> {
        let value = self.resources.integer(id)
            .map_err(|detail| SettingsBootstrapError::DefaultInput { detail })?;
        Self::load_setting(statement, path, key, &value.to_string())
    }

    /// DatabaseHelper.loadStringSetting using the original Context's selected string.
    pub fn load_string_setting(&self, statement: &mut rusqlite::Statement<'_>, path: &Path,
        key: &str, id: u32) -> Result<(), SettingsBootstrapError> {
        let value = self.resources.string(id)
            .map_err(|detail| SettingsBootstrapError::DefaultInput { detail })?;
        Self::load_setting(statement, path, key, &value)
    }

    /// DatabaseHelper.loadFractionSetting retains Float.toString before SQLite text binding.
    pub fn load_fraction_setting(&self, statement: &mut rusqlite::Statement<'_>, path: &Path,
        key: &str, id: u32, base: i32) -> Result<(), SettingsBootstrapError> {
        let value = self.resources.fraction(id, base, base)
            .map_err(|detail| SettingsBootstrapError::DefaultInput { detail })?;
        Self::load_setting(statement, path, key, &native_float_client::to_string(value))
    }

    /// DatabaseHelper.loadVolumeLevels. Caller owns the onCreate transaction; the original
    /// config_voice_capable read uses this provider's Resources after the seven volume rows.
    /// This does not create a database or declare first-boot initialization complete.
    pub fn load_volume_levels(
        &self,
        database: &Connection,
        path: &Path,
    ) -> Result<(), SettingsBootstrapError> {
        use native_audio_system_client as audio;
        let mut statement = database.prepare(
            "INSERT OR IGNORE INTO system(name,value) VALUES(?,?);"
        ).map_err(|error| database_error(path, error))?;
        for (name, stream) in [
            ("volume_music", audio::STREAM_MUSIC),
            ("volume_ring", audio::STREAM_RING),
            ("volume_system", audio::STREAM_SYSTEM),
            ("volume_voice", audio::STREAM_VOICE_CALL),
            ("volume_alarm", audio::STREAM_ALARM),
            ("volume_notification", audio::STREAM_NOTIFICATION),
            ("volume_bluetooth_sco", audio::STREAM_BLUETOOTH_SCO),
        ] {
            let value = audio::get_default_stream_volume(stream)
                .map_err(|detail| SettingsBootstrapError::DefaultInput { detail })?;
            statement.execute([name, &value.to_string()])
                .map_err(|error| database_error(path, error))?;
        }
        let mut affected = (1 << audio::STREAM_RING) | (1 << audio::STREAM_NOTIFICATION)
            | (1 << audio::STREAM_SYSTEM) | (1 << audio::STREAM_SYSTEM_ENFORCED);
        if !self.resources.boolean(framework_ids::CONFIG_VOICE_CAPABLE)
            .map_err(|detail| SettingsBootstrapError::DefaultInput { detail })? {
            affected |= 1 << audio::STREAM_MUSIC;
        }
        statement.execute(["mode_ringer_streams_affected", &affected.to_string()])
            .map_err(|error| database_error(path, error))?;
        statement.execute(["mute_streams_affected", &audio::DEFAULT_MUTE_STREAMS_AFFECTED.to_string()])
            .map_err(|error| database_error(path, error))?;
        Ok(())
    }

    /// DatabaseHelper.loadSystemSettings. Preserve each original accessor/insert in order,
    /// including the second haptic-feedback read before its INSERT OR IGNORE.
    pub fn load_system_settings(&self, database: &Connection, path: &Path)
        -> Result<(), SettingsBootstrapError> {
        let mut s = database.prepare("INSERT OR IGNORE INTO system(name,value) VALUES(?,?);")
            .map_err(|error| database_error(path, error))?;
        self.load_boolean_setting(&mut s, path, "dim_screen", ids::DEF_DIM_SCREEN)?;
        self.load_integer_setting(&mut s, path, "screen_off_timeout", ids::DEF_SCREEN_OFF_TIMEOUT)?;
        Self::load_setting(&mut s, path, "dtmf_tone_type", "0")?;
        Self::load_setting(&mut s, path, "hearing_aid", "0")?;
        Self::load_setting(&mut s, path, "tty_mode", "0")?;
        self.load_integer_setting(&mut s, path, "screen_brightness", ids::DEF_SCREEN_BRIGHTNESS)?;
        self.load_boolean_setting(&mut s, path, "screen_brightness_mode",
            ids::DEF_SCREEN_BRIGHTNESS_AUTOMATIC_MODE)?;
        self.load_boolean_setting(&mut s, path, "accelerometer_rotation",
            ids::DEF_ACCELEROMETER_ROTATION)?;
        self.load_integer_setting(&mut s, path, "user_rotation", ids::DEF_USER_ROTATION)?;
        self.load_boolean_setting(&mut s, path, "haptic_feedback_enabled", ids::DEF_HAPTIC_FEEDBACK)?;
        self.load_boolean_setting(&mut s, path, "notification_light_pulse", ids::DEF_NOTIFICATION_PULSE)?;
        // loadUISoundEffectsSettings follows loadDefaultHapticSettings.
        self.load_boolean_setting(&mut s, path, "dtmf_tone", ids::DEF_DTMF_TONES_ENABLED)?;
        self.load_boolean_setting(&mut s, path, "sound_effects_enabled", ids::DEF_SOUND_EFFECTS_ENABLED)?;
        self.load_boolean_setting(&mut s, path, "haptic_feedback_enabled", ids::DEF_HAPTIC_FEEDBACK)?;
        self.load_integer_setting(&mut s, path, "lockscreen_sounds_enabled",
            ids::DEF_LOCKSCREEN_SOUNDS_ENABLED)?;
        self.load_integer_setting(&mut s, path, "pointer_speed", ids::DEF_POINTER_SPEED)
    }

    /// DatabaseHelper.loadDefaultAnimationSettings, called with the global-table statement.
    pub fn load_default_animation_settings(&self, statement: &mut rusqlite::Statement<'_>,
        path: &Path) -> Result<(), SettingsBootstrapError> {
        self.load_fraction_setting(statement, path, "window_animation_scale",
            ids::DEF_WINDOW_ANIMATION_SCALE, 1)?;
        self.load_fraction_setting(statement, path, "transition_animation_scale",
            ids::DEF_WINDOW_TRANSITION_SCALE, 1)
    }

    /// DatabaseHelper.loadSecureSettings and its original loadSecure35Settings prefix.
    /// Properties remain live reads at their original positions; Resources are not prefetched.
    pub fn load_secure_settings(&self, database: &Connection, path: &Path)
        -> Result<(), SettingsBootstrapError> {
        let mut s = database.prepare("INSERT OR IGNORE INTO secure(name,value) VALUES(?,?);")
            .map_err(|error| database_error(path, error))?;
        let mock = rustutils::system_properties::read("ro.allow.mock.location")
            .map_err(|error| SettingsBootstrapError::DefaultInput { detail: error.to_string() })?;
        Self::load_setting(&mut s, path, "mock_location",
            if mock.as_deref() == Some("1") { "1" } else { "0" })?;
        self.load_boolean_setting(&mut s, path, "backup_enabled", ids::DEF_BACKUP_ENABLED)?;
        self.load_string_setting(&mut s, path, "backup_transport", ids::DEF_BACKUP_TRANSPORT)?;
        self.load_boolean_setting(&mut s, path, "mount_play_not_snd",
            ids::DEF_MOUNT_PLAY_NOTIFICATION_SND)?;
        self.load_boolean_setting(&mut s, path, "mount_ums_autostart", ids::DEF_MOUNT_UMS_AUTOSTART)?;
        self.load_boolean_setting(&mut s, path, "mount_ums_prompt", ids::DEF_MOUNT_UMS_PROMPT)?;
        self.load_boolean_setting(&mut s, path, "mount_ums_notify_enabled", ids::DEF_MOUNT_UMS_NOTIFY_ENABLED)?;
        self.load_integer_setting(&mut s, path, "long_press_timeout", ids::DEF_LONG_PRESS_TIMEOUT_MILLIS)?;
        self.load_boolean_setting(&mut s, path, "touch_exploration_enabled",
            ids::DEF_TOUCH_EXPLORATION_ENABLED)?;
        self.load_boolean_setting(&mut s, path, "speak_password", ids::DEF_ACCESSIBILITY_SPEAK_PASSWORD)?;
        let disabled = rustutils::system_properties::read_bool("ro.lockscreen.disable.default", false)
            .map_err(|error| SettingsBootstrapError::DefaultInput { detail: error.to_string() })?;
        if disabled { Self::load_setting(&mut s, path, "lockscreen.disabled", "1")?; }
        else { self.load_boolean_setting(&mut s, path, "lockscreen.disabled", ids::DEF_LOCKSCREEN_DISABLED)?; }
        self.load_boolean_setting(&mut s, path, "screensaver_enabled",
            framework_ids::CONFIG_DREAMSENABLEDBYDEFAULT)?;
        self.load_boolean_setting(&mut s, path, "screensaver_activate_on_dock",
            framework_ids::CONFIG_DREAMSACTIVATEDONDOCKBYDEFAULT)?;
        self.load_boolean_setting(&mut s, path, "screensaver_activate_on_sleep",
            framework_ids::CONFIG_DREAMSACTIVATEDONSLEEPBYDEFAULT)?;
        self.load_string_setting(&mut s, path, "screensaver_default_component",
            framework_ids::CONFIG_DREAMSDEFAULTCOMPONENT)?;
        self.load_boolean_setting(&mut s, path, "accessibility_display_magnification_enabled",
            ids::DEF_ACCESSIBILITY_DISPLAY_MAGNIFICATION_ENABLED)?;
        self.load_fraction_setting(&mut s, path, "accessibility_display_magnification_scale",
            ids::DEF_ACCESSIBILITY_DISPLAY_MAGNIFICATION_SCALE, 1)?;
        self.load_boolean_setting(&mut s, path, "user_setup_complete", ids::DEF_USER_SETUP_COMPLETE)?;
        self.load_string_setting(&mut s, path, "immersive_mode_confirmations",
            ids::DEF_IMMERSIVE_MODE_CONFIRMATIONS)?;
        self.load_boolean_setting(&mut s, path, "install_non_market_apps", ids::DEF_INSTALL_NON_MARKET_APPS)?;
        self.load_boolean_setting(&mut s, path, "wake_gesture_enabled", ids::DEF_WAKE_GESTURE_ENABLED)?;
        self.load_integer_setting(&mut s, path, "lock_screen_show_notifications",
            ids::DEF_LOCK_SCREEN_SHOW_NOTIFICATIONS)?;
        self.load_boolean_setting(&mut s, path, "lock_screen_allow_private_notifications",
            ids::DEF_LOCK_SCREEN_ALLOW_PRIVATE_NOTIFICATIONS)?;
        self.load_integer_setting(&mut s, path, "sleep_timeout", ids::DEF_SLEEP_TIMEOUT)
    }

    /// DatabaseHelper.loadGlobalSettings for user zero's onCreate.
    /// The Resources.getString(id, Build.MODEL) call uses this provider's
    /// Resources/configuration and libcore Formatter; it is evaluated at the original
    /// statement position, not prefetched or replaced by a Settings-local formatter.
    /// Caller retains the SQLiteOpenHelper transaction. This alone does not create a database.
    pub fn load_global_settings(&self, database: &Connection, path: &Path)
        -> Result<(), SettingsBootstrapError> {
        let input_error = |detail| SettingsBootstrapError::DefaultInput { detail };
        let mut s = database.prepare("INSERT OR IGNORE INTO global(name,value) VALUES(?,?);")
            .map_err(|error| database_error(path, error))?;
        self.load_boolean_setting(&mut s, path, "airplane_mode_on",
            ids::DEF_AIRPLANE_MODE_ON)?;
        self.load_boolean_setting(&mut s, path, "theater_mode_on",
            ids::DEF_THEATER_MODE_ON)?;
        self.load_string_setting(&mut s, path, "airplane_mode_radios",
            ids::DEF_AIRPLANE_MODE_RADIOS)?;
        self.load_string_setting(&mut s, path, "satellite_mode_radios",
            ids::DEF_SATELLITE_MODE_RADIOS)?;
        self.load_integer_setting(&mut s, path, "satellite_mode_enabled",
            ids::DEF_SATELLITE_MODE_ENABLED)?;
        self.load_string_setting(&mut s, path, "airplane_mode_toggleable_radios",
            ids::AIRPLANE_MODE_TOGGLEABLE_RADIOS)?;
        self.load_boolean_setting(&mut s, path, "assisted_gps_enabled",
            ids::ASSISTED_GPS_ENABLED)?;
        self.load_boolean_setting(&mut s, path, "auto_time",
            ids::DEF_AUTO_TIME)?;
        self.load_boolean_setting(&mut s, path, "auto_time_zone",
            ids::DEF_AUTO_TIME_ZONE)?;
        let qemu = native_system_properties::get("ro.boot.qemu")
            .map_err(|error| input_error(error.to_string()))?;
        let stay = qemu == "1" || self.resources.boolean(ids::DEF_STAY_ON_WHILE_PLUGGED_IN)
            .map_err(input_error)?;
        Self::load_setting(&mut s, path, "stay_on_while_plugged_in", if stay { "1" } else { "0" })?;
        self.load_integer_setting(&mut s, path, "wifi_sleep_policy",
            ids::DEF_WIFI_SLEEP_POLICY)?;
        // AudioManager.RINGER_MODE_NORMAL is the original compile-time value 2.
        Self::load_setting(&mut s, path, "mode_ringer", "2")?;
        self.load_default_animation_settings(&mut s, path)?;
        self.load_boolean_setting(&mut s, path, "wifi_on",
            ids::DEF_WIFI_ON)?;
        self.load_boolean_setting(&mut s, path, "wifi_networks_available_notification_on",
            ids::DEF_NETWORKS_AVAILABLE_NOTIFICATION_ON)?;
        self.load_boolean_setting(&mut s, path, "bluetooth_on",
            ids::DEF_BLUETOOTH_ON)?;
        self.load_integer_setting(&mut s, path, "cell_on",
            ids::DEF_CELL_ON)?;
        // RILConstants.CDMA_CELL_BROADCAST_SMS_DISABLED = 1.
        Self::load_setting(&mut s, path, "cdma_cell_broadcast_sms", "1")?;
        let roaming = native_telephony_properties::data_roaming().map_err(input_error)?.unwrap_or(false);
        Self::load_setting(&mut s, path, "data_roaming", if roaming { "1" } else { "0" })?;
        self.load_boolean_setting(&mut s, path, "device_provisioned",
            ids::DEF_DEVICE_PROVISIONED)?;
        let maximum = self.resources.integer(ids::DEF_DOWNLOAD_MANAGER_MAX_BYTES_OVER_MOBILE)
            .map_err(input_error)?;
        if maximum > 0 {
            Self::load_setting(&mut s, path, "download_manager_max_bytes_over_mobile",
                &maximum.to_string())?;
        }
        let recommended = self.resources.integer(ids::DEF_DOWNLOAD_MANAGER_RECOMMENDED_MAX_BYTES_OVER_MOBILE)
            .map_err(input_error)?;
        if recommended > 0 {
            Self::load_setting(&mut s, path, "download_manager_recommended_max_bytes_over_mobile",
                &recommended.to_string())?;
        }
        let mobile = native_telephony_properties::mobile_data().map_err(input_error)?.unwrap_or(true);
        Self::load_setting(&mut s, path, "mobile_data", if mobile { "1" } else { "0" })?;
        self.load_boolean_setting(&mut s, path, "netstats_enabled",
            ids::DEF_NETSTATS_ENABLED)?;
        self.load_boolean_setting(&mut s, path, "usb_mass_storage_enabled",
            ids::DEF_USB_MASS_STORAGE_ENABLED)?;
        self.load_integer_setting(&mut s, path, "wifi_max_dhcp_retry_count",
            ids::DEF_MAX_DHCP_RETRIES)?;
        self.load_boolean_setting(&mut s, path, "wifi_display_on",
            ids::DEF_WIFI_DISPLAY_ON)?;
        self.load_string_setting(&mut s, path, "lock_sound",
            ids::DEF_LOCK_SOUND)?;
        self.load_string_setting(&mut s, path, "unlock_sound",
            ids::DEF_UNLOCK_SOUND)?;
        self.load_string_setting(&mut s, path, "trusted_sound",
            ids::DEF_TRUSTED_SOUND)?;
        self.load_integer_setting(&mut s, path, "power_sounds_enabled",
            ids::DEF_POWER_SOUNDS_ENABLED)?;
        self.load_string_setting(&mut s, path, "low_battery_sound",
            ids::DEF_LOW_BATTERY_SOUND)?;
        self.load_integer_setting(&mut s, path, "dock_sounds_enabled",
            ids::DEF_DOCK_SOUNDS_ENABLED)?;
        self.load_integer_setting(&mut s, path, "dock_sounds_enabled_when_accessbility",
            ids::DEF_DOCK_SOUNDS_ENABLED_WHEN_ACCESSIBILITY)?;
        self.load_string_setting(&mut s, path, "desk_dock_sound",
            ids::DEF_DESK_DOCK_SOUND)?;
        self.load_string_setting(&mut s, path, "desk_undock_sound",
            ids::DEF_DESK_UNDOCK_SOUND)?;
        self.load_string_setting(&mut s, path, "car_dock_sound",
            ids::DEF_CAR_DOCK_SOUND)?;
        self.load_string_setting(&mut s, path, "car_undock_sound",
            ids::DEF_CAR_UNDOCK_SOUND)?;
        self.load_integer_setting(&mut s, path, "dock_audio_media_enabled",
            ids::DEF_DOCK_AUDIO_MEDIA_ENABLED)?;
        Self::load_setting(&mut s, path, "set_install_location", "0")?;
        // InstallLocationUtils.APP_INSTALL_AUTO = 0.
        Self::load_setting(&mut s, path, "default_install_location", "0")?;
        Self::load_setting(&mut s, path, "emergency_tone", "0")?;
        Self::load_setting(&mut s, path, "call_auto_retry", "0")?;
        self.load_preferred_network_mode(&mut s, path)?;
        // Phone.PREFERRED_CDMA_SUBSCRIPTION = TelephonyManager.CDMA_SUBSCRIPTION_RUIM_SIM = 0.
        let subscription = native_system_properties::get_int("ro.telephony.default_cdma_sub", 0)
            .map_err(|error| input_error(error.to_string()))?;
        Self::load_setting(&mut s, path, "subscription_mode", &subscription.to_string())?;
        self.load_integer_setting(&mut s, path, "low_battery_sound_timeout",
            ids::DEF_LOW_BATTERY_SOUND_TIMEOUT)?;
        self.load_integer_setting(&mut s, path, "wifi_scan_always_enabled",
            ids::DEF_WIFI_SCAN_ALWAYS_AVAILABLE)?;
        self.load_integer_setting(&mut s, path, "heads_up_notifications_enabled",
            ids::DEF_HEADS_UP_ENABLED)?;
        let model = native_build_time::model().map_err(|error| input_error(error.to_string()))?;
        let name = self.resources.string_with_argument(ids::DEF_DEVICE_NAME_SIMPLE, &model).map_err(input_error)?;
        Self::load_setting(&mut s, path, "device_name", &name)?;
        let lid = if self.resources.boolean(framework_ids::CONFIG_LIDCONTROLSSLEEP)
            .map_err(input_error)? { "1" }
        else if self.resources.boolean(framework_ids::CONFIG_LIDCONTROLSSCREENLOCK)
            .map_err(input_error)? { "2" }
        else { "0" };
        Self::load_setting(&mut s, path, "lid_behavior", lid)?;
        Ok(())
    }

    /// Constructs the bootstrap adapter from the live build ID and platform crypto authority.
    pub fn new(
        build_id: impl Into<String>,
        identifiers: Arc<dyn SettingsIdentifierCryptoAuthority>,
        resources: Arc<dyn SettingsDatabaseResources>,
        telephony: Arc<dyn SettingsDatabaseTelephony>,
        context: Arc<dyn SettingsDatabaseContext>,
        upgrade: Arc<dyn UpgradeEnvironment>,
    ) -> Result<Self, SettingsBootstrapError> {
        let build_id = build_id.into();
        if build_id.is_empty() || !valid_xml_text(&build_id) {
            return Err(SettingsBootstrapError::InvalidLegacyText {
                table: "global",
                name: DATABASE_CREATION_BUILDID.to_owned(),
            });
        }
        Ok(Self {
            build_id,
            identifiers,
            resources,
            telephony,
            context,
            upgrade,
        })
    }

    fn prepare(
        &self,
        data_root: &Path,
        user_id: u32,
        system_user: bool,
    ) -> Result<(), SettingsBootstrapError> {
        let paths = SettingsBootstrapPaths::new(data_root, user_id, system_user);
        if paths.marker_exists().map_err(|source| SettingsBootstrapError::Io {
            operation: "migration marker exists", path: paths.marker().to_path_buf(), source,
        })? {
            if system_user {
                let secure = read_upgrade_document(&paths.secure)?;
                if secure.version != CURRENT_SETTINGS_VERSION {
                    let global = read_upgrade_document(paths.marker())?;
                    let system = read_upgrade_document(&paths.system)?;
                    return self.upgrade_and_persist(&paths, global, secure, system);
                }
            }
            return Ok(());
        }

        // DatabaseHelper.dbNameForUser: system user uses the real provider Context; other
        // users use their original absolute system-user path (or an in-memory new database).
        let database = if user_id == 0 {
            self.context.database_path("settings.db")
                .map_err(SettingsBootstrapError::Original)?
        } else {
            let path = data_root.join("system/users").join(user_id.to_string()).join("settings.db");
            if !database_file_exists(&path)? {
                log::info!(target: "DatabaseHelper", "No previous database file exists - running in in-memory mode");
                PathBuf::from(":memory:")
            } else {
                self.context.database_path(path.to_str().ok_or_else(|| SettingsBootstrapError::DefaultInput {
                    detail: "non-UTF-8 Settings database name".to_owned(),
                })?).map_err(SettingsBootstrapError::Original)?
            }
        };
        let name: Vec<u16> = database.to_str().ok_or_else(|| SettingsBootstrapError::DefaultInput {
            detail: "non-UTF-8 Settings database path".to_owned(),
        })?.encode_utf16().collect();
        let mut primary = native_sqlite_runtime_client::PrimaryConnection::open(
            &name, native_sqlite_runtime_client::WalMode::Default)
            .map_err(|detail| SettingsBootstrapError::Database { path: database.clone(), detail })?;
        let version = primary.version()
            .map_err(|detail| SettingsBootstrapError::Database { path: database.clone(), detail })?;
        if version == 0 {
            primary.create_version(DATABASE_VERSION, |connection| {
                // The selected AOSP XML has eight category-only bookmarks. Keep unconnected
                // package-label branches explicit instead of returning fake NameNotFound/data.
                self.on_create(connection, &database, user_id,
                    |_| Err("bookmark PackageManager activity-title path is not connected".to_owned()),
                    |_| Err("bookmark PackageManager canonical-name path is not connected".to_owned()))
                    .map_err(|e| e.to_string())
            }).map_err(|detail| SettingsBootstrapError::Database { path: database.clone(), detail })?;
        } else if version != DATABASE_VERSION {
            return Err(SettingsBootstrapError::LegacyDatabaseUpgradeUnavailable {
                path: database,
                found: version,
            });
        }

        let connection = primary.connection();
        let transaction = connection
            .transaction()
            .map_err(|error| database_error(&database, error))?;
        let system = read_legacy_table(&transaction, &database, "system")?;
        let mut secure = read_legacy_table(&transaction, &database, "secure")?;
        ensure_android_id(&mut secure, self.identifiers.as_ref())?;
        let mut global = if system_user {
            read_legacy_table(&transaction, &database, "global")?
        } else {
            Vec::new()
        };
        if system_user
            && !global
                .iter()
                .any(|row| row.name == DATABASE_CREATION_BUILDID)
        {
            global.push(LegacySetting {
                name: DATABASE_CREATION_BUILDID.to_owned(),
                value: Some(self.build_id.clone()),
            });
        }
        transaction.rollback().map_err(|error| database_error(&database, error))?;
        if system_user {
            return self.upgrade_and_persist(&paths, legacy_document(global),
                legacy_document(secure), legacy_document(system));
        }

        // AOSP's legacy migration marker for secondary users is Secure.
        write_legacy_document(&paths.system, &system)?;
        write_legacy_document(&paths.secure, &secure)?;
        Err(upgrade_dependency(user_id, DATABASE_VERSION))
    }

    fn upgrade_and_persist(&self, paths: &SettingsBootstrapPaths, mut global: SettingsDocument,
        mut secure: SettingsDocument, mut system: SettingsDocument) -> Result<(), SettingsBootstrapError> {
        if !(DATABASE_VERSION..CURRENT_SETTINGS_VERSION).contains(&secure.version) {
            return Err(upgrade_dependency(0, secure.version));
        }
        let ssaid_path = paths.secure.with_file_name(SETTINGS_FILE_SSAID);
        let mut ssaid = read_optional_upgrade_document(&ssaid_path)?
            .unwrap_or_else(|| SettingsDocument::with_version(-1));
        let old_ssaid = ssaid.clone();
        upgrade_system_user(&mut global, &mut secure, &mut system, &mut ssaid,
            self.resources.as_ref(), self.upgrade.as_ref())?;
        let binary = binary_xml_default().map_err(|error| SettingsBootstrapError::Original(error.into_callback_failure()))?;
        if old_ssaid != ssaid { persist_upgrade_document(&ssaid_path, &ssaid, binary)?; }
        persist_upgrade_document(&paths.system, &system, binary)?;
        persist_upgrade_document(&paths.secure, &secure, binary)?;
        persist_upgrade_document(paths.marker(), &global, binary)
    }
}

impl SettingsStateBootstrapAuthority for NativeSettingsStateBootstrap {
    fn prepare_user_settings_state(
        &self,
        data_root: &Path,
        user_id: u32,
        system_user: bool,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.prepare(data_root, user_id, system_user)
            .map_err(SettingsBootstrapError::into_callback_failure)
    }
}

struct SettingsBootstrapPaths {
    system: PathBuf,
    secure: PathBuf,
    global: Option<PathBuf>,
}

impl SettingsBootstrapPaths {
    fn new(data_root: &Path, user_id: u32, system_user: bool) -> Self {
        let user_root = data_root.join("system/users").join(user_id.to_string());
        Self {
            system: user_root.join(SETTINGS_FILE_SYSTEM),
            secure: user_root.join(SETTINGS_FILE_SECURE),
            global: system_user.then(|| user_root.join(SETTINGS_FILE_GLOBAL)),
        }
    }

    fn marker(&self) -> &Path {
        self.global.as_deref().unwrap_or(&self.secure)
    }

    fn marker_exists(&self) -> io::Result<bool> {
        atomic_file_exists(self.marker())
    }

}

fn database_file_exists(path: &Path) -> Result<bool, SettingsBootstrapError> {
    native_file_path_client::FilePath::from_native_path(path)
        .map_err(|error| SettingsBootstrapError::DefaultInput { detail: error.to_string() })?
        .exists().map_err(|error| SettingsBootstrapError::DefaultInput { detail: error.to_string() })
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct LegacySetting {
    name: String,
    value: Option<String>,
}

fn legacy_document(rows: Vec<LegacySetting>) -> SettingsDocument {
    let mut document = SettingsDocument::with_version(DATABASE_VERSION);
    for row in rows {
        let value = row.value.as_deref().filter(|value| *value != "null").map(JavaString::from_rust);
        let id = document.allocate_id();
        document.settings.push(SettingRecord { id, name: row.name, value: value.clone(),
            default_from_system: value.is_some(), default_value: value,
            package_name: SYSTEM_PACKAGE_NAME.to_owned(), tag: None, preserve_in_restore: false });
    }
    document
}

fn read_optional_upgrade_document(path: &Path) -> Result<Option<SettingsDocument>, SettingsBootstrapError> {
    let data = read_atomic_bytes(path).map_err(|source| SettingsBootstrapError::Io {
        operation: "read original SettingsState for upgrade", path: path.to_owned(), source,
    })?;
    data.map(|bytes| parse_settings_document(&bytes).map_err(|error| match error {
        ParseFailure::Original(error) => SettingsBootstrapError::Original(error),
        ParseFailure::Malformed(detail) => SettingsBootstrapError::DefaultInput {
            detail: format!("upgrade {}: {detail}", path.display()),
        },
    })).transpose()
}

fn read_upgrade_document(path: &Path) -> Result<SettingsDocument, SettingsBootstrapError> {
    read_optional_upgrade_document(path)?
        .ok_or_else(|| SettingsBootstrapError::DefaultInput {
            detail: format!("missing original SettingsState {}", path.display()),
        })
}

fn persist_upgrade_document(path: &Path, state: &SettingsDocument, binary: bool)
    -> Result<(), SettingsBootstrapError> {
    persist_state_file(path, state, binary).map_err(|error|
        SettingsBootstrapError::Original(error.into_callback_failure()))
}

fn read_legacy_table(
    connection: &Connection,
    database: &Path,
    table: &'static str,
) -> Result<Vec<LegacySetting>, SettingsBootstrapError> {
    let sql = match table {
        "system" => "SELECT _id,name,value FROM system ORDER BY _id",
        "secure" => "SELECT _id,name,value FROM secure ORDER BY _id",
        "global" => "SELECT _id,name,value FROM global ORDER BY _id",
        _ => unreachable!("legacy table is statically selected"),
    };
    let mut statement = connection
        .prepare(sql)
        .map_err(|error| database_error(database, error))?;
    let rows = statement
        .query_map([], |row| {
            Ok(LegacySetting {
                name: row.get(1)?,
                value: row.get(2)?,
            })
        })
        .map_err(|error| database_error(database, error))?;
    let settings = rows
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| database_error(database, error))?;
    for setting in &settings {
        if setting.name.is_empty()
            || !valid_xml_text(&setting.name)
            || matches!(setting.value.as_deref(), Some(value) if !valid_xml_text(value))
        {
            return Err(SettingsBootstrapError::InvalidLegacyText {
                table,
                name: setting.name.clone(),
            });
        }
    }
    Ok(settings)
}

fn ensure_android_id(
    secure: &mut Vec<LegacySetting>,
    identifiers: &dyn SettingsIdentifierCryptoAuthority,
) -> Result<(), SettingsBootstrapError> {
    if secure.iter().any(|setting| setting.name == ANDROID_ID) {
        return Ok(());
    }
    let mut random = [0_u8; 8];
    identifiers
        .fill_secure_random(&mut random)
        .map_err(|detail| SettingsBootstrapError::Identifier { detail })?;
    secure.push(LegacySetting {
        name: ANDROID_ID.to_owned(),
        value: Some(format!("{:x}", u64::from_be_bytes(random))),
    });
    Ok(())
}

fn write_legacy_document(
    path: &Path,
    settings: &[LegacySetting],
) -> Result<(), SettingsBootstrapError> {
    #[cfg(target_os = "android")]
    let mut destination = settings_state_atomic_file(path)
        .map_err(SettingsBootstrapError::Original)?;
    #[cfg(target_os = "android")]
    let opened = destination.start_write().map(ScopedOutput);
    #[cfg(not(target_os = "android"))]
    let opened = start_atomic_write(path).map(|(output, _)| output);
    let mut output = opened.map_err(|source| SettingsBootstrapError::Io {
            operation: "start atomic Settings migration write",
            path: path.to_owned(),
            source,
        })?;
    let result = (|| -> io::Result<()> {
        output.write_all(b"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?>\n")?;
        writeln!(output, "<settings version=\"{DATABASE_VERSION}\">")?;
        for (id, setting) in settings.iter().enumerate() {
            write!(
                output,
                "  <setting id=\"{id}\" name=\"{}\"",
                escape_xml(&setting.name)
            )?;
            match setting.value.as_deref() {
                Some(value) => writeln!(
                    output,
                    " value=\"{}\" package=\"{SYSTEM_PACKAGE_NAME}\" defaultValue=\"{}\" defaultSysSet=\"true\" tag=\"null\" />",
                    escape_xml(value),
                    escape_xml(value),
                )?,
                None => writeln!(
                    output,
                    " value=\"null\" package=\"{SYSTEM_PACKAGE_NAME}\" />"
                )?,
            }
        }
        output.write_all(b"</settings>\n<namespaceHashes></namespaceHashes>\n")?;
        #[cfg(target_os = "android")]
        { destination.finish_write(Some(&output.0)) }
        #[cfg(not(target_os = "android"))]
        { finish_atomic_write(path, &output) }
    })();
    if let Err(source) = result {
        #[cfg(target_os = "android")]
        let rollback = destination.fail_write(Some(&output.0));
        #[cfg(not(target_os = "android"))]
        let rollback = fail_atomic_write(path, &output);
        let source = rollback.err().unwrap_or(source);
        return Err(SettingsBootstrapError::Io {
            operation: "write migrated Settings XML",
            path: path.to_owned(),
            source,
        });
    }
    Ok(())
}

fn upgrade_dependency(user_id: u32, version: i32) -> SettingsBootstrapError {
    let dependency = match version {
        i32::MIN..=117 => "DatabaseHelper version-118 rebuild authority",
        118..=219 => "the secondary-user API-34 SettingsState upgrade",
        _ => "a supported API-34 SettingsState version",
    };
    SettingsBootstrapError::UpgradeDependencyUnavailable {
        user_id,
        from_version: version,
        dependency,
    }
}

fn database_error(path: &Path, error: rusqlite::Error) -> SettingsBootstrapError {
    SettingsBootstrapError::Database {
        path: path.to_owned(),
        detail: error.to_string(),
    }
}

fn valid_xml_text(value: &str) -> bool {
    value.chars().all(|character| {
        matches!(character, '\u{9}' | '\u{a}' | '\u{d}')
            || ('\u{20}'..='\u{d7ff}').contains(&character)
            || ('\u{e000}'..='\u{fffd}').contains(&character)
            || ('\u{10000}'..='\u{10ffff}').contains(&character)
    })
}

fn escape_xml(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '\"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            _ => escaped.push(character),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct Crypto;

    // Existing migration tests do not execute DatabaseHelper.onCreate or read Resources.
    struct UnusedResources;
    struct DatabaseContext(PathBuf);
    impl UpgradeEnvironment for UnusedResources {
        fn is_device_upgrading(&self) -> Result<bool, SettingsBootstrapError> { panic!("unexpected upgrade check") }
        fn legacy_ssaid_packages(&self, _: i32) -> Result<Vec<(u32, String)>, SettingsBootstrapError> { panic!("unexpected package query") }
        fn unknown_sources_restricted(&self, _: i32) -> Result<bool, SettingsBootstrapError> { panic!("unexpected user query") }
        fn default_vr_listeners(&self) -> Result<Vec<String>, SettingsBootstrapError> { panic!("unexpected VR query") }
        fn is_system_package(&self, _: i32, _: &str) -> Result<bool, SettingsBootstrapError> { panic!("unexpected package query") }
        fn set_two_button_navigation(&self) -> Result<(), SettingsBootstrapError> { panic!("unexpected overlay change") }
        fn migrate_gestural_overlay(&self, _: i32, _: u32) -> Result<Option<f32>, SettingsBootstrapError> { panic!("unexpected overlay change") }
        fn accessibility_menu_migration(&self, _: i32) -> Result<Option<(String, String)>, SettingsBootstrapError> { panic!("unexpected accessibility query") }
        fn has_system_feature(&self, _: &str) -> Result<bool, SettingsBootstrapError> { panic!("unexpected feature query") }
    }
    impl SettingsDatabaseContext for DatabaseContext {
        fn database_path(&self, name: &str) -> Result<PathBuf, native_handler_runtime::CallbackFailure> {
            assert_eq!(name, "settings.db");
            Ok(self.0.join("user_de/0/com.android.providers.settings/databases/settings.db"))
        }
    }
    impl SettingsDatabaseTelephony for UnusedResources {
        fn supported_modem_count(&self) -> Result<i32, String> { panic!("unexpected modem count") }
    }
    impl SettingsDatabaseResources for UnusedResources {
        fn string_with_argument(&self, _: u32, _: &str) -> Result<String, String> {
            Err("migration-only test unexpectedly formatted a default resource".to_owned())
        }
        fn xml(&self, _: u32) -> Result<native_system_resources_client::XmlResourceParser, String> {
            panic!("legacy migration does not read resource XML")
        }
        fn boolean(&self, _: u32) -> Result<bool, String> { Err("default resource unavailable".to_owned()) }
        fn integer(&self, _: u32) -> Result<i32, String> { panic!("unexpected resource read") }
        fn string(&self, _: u32) -> Result<String, String> { panic!("unexpected resource read") }
        fn optional_string_array(&self, _: u32) -> Result<Option<Vec<Option<String>>>, String> {
            panic!("unexpected resource read")
        }
        fn fraction(&self, _: u32, _: i32, _: i32) -> Result<f32, String> {
            panic!("unexpected resource read")
        }
    }

    impl SettingsIdentifierCryptoAuthority for Crypto {
        fn fill_secure_random(&self, destination: &mut [u8]) -> Result<(), String> {
            destination.fill(0x12);
            Ok(())
        }

        fn hmac_sha256(&self, _key: &[u8], _payload: &[u8]) -> Result<[u8; 32], String> {
            Ok([0; 32])
        }
    }

    fn temporary_root(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "native-settings-bootstrap-{name}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn create_database(root: &Path, version: i32) -> PathBuf {
        let database = root.join("user_de/0/com.android.providers.settings/databases/settings.db");
        fs::create_dir_all(database.parent().unwrap()).unwrap();
        let connection = Connection::open(&database).unwrap();
        for table in ["system", "secure", "global"] {
            connection
                .execute_batch(&format!(
                    "CREATE TABLE {table} (_id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT UNIQUE ON CONFLICT REPLACE, value TEXT);"
                ))
                .unwrap();
        }
        connection
            .execute(
                "INSERT INTO secure(name,value) VALUES(?1,?2)",
                params!["fixture", "<&fixture"],
            )
            .unwrap();
        connection
            .pragma_update(None, "user_version", version)
            .unwrap();
        database
    }

    #[test]
    fn version_118_migration_retains_database_until_full_upgrade() {
        let root = temporary_root("v118");
        let database = create_database(&root, DATABASE_VERSION);
        let bootstrap = NativeSettingsStateBootstrap::new("BUILD", Arc::new(Crypto), Arc::new(UnusedResources), Arc::new(UnusedResources), Arc::new(DatabaseContext(root.clone())), Arc::new(UnusedResources)).unwrap();
        assert!(matches!(
            bootstrap.prepare(&root, 0, true),
            Err(SettingsBootstrapError::DefaultInput { detail }) if detail == "default resource unavailable"
        ));
        assert!(database.exists());
        let user = root.join("system/users/0");
        assert!(!user.join(SETTINGS_FILE_SYSTEM).exists());
        assert!(!user.join(SETTINGS_FILE_SECURE).exists());
        assert!(!user.join(SETTINGS_FILE_GLOBAL).exists());
        let value: String = Connection::open(database).unwrap().query_row(
            "SELECT value FROM secure WHERE name = 'fixture'", [], |row| row.get(0)).unwrap();
        assert_eq!(value, "<&fixture");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn pre_118_database_is_never_relabelled_or_deleted() {
        let root = temporary_root("old");
        let database = create_database(&root, 117);
        let bootstrap = NativeSettingsStateBootstrap::new("BUILD", Arc::new(Crypto), Arc::new(UnusedResources), Arc::new(UnusedResources), Arc::new(DatabaseContext(root.clone())), Arc::new(UnusedResources)).unwrap();
        assert!(matches!(
            bootstrap.prepare(&root, 0, true),
            Err(SettingsBootstrapError::LegacyDatabaseUpgradeUnavailable { found: 117, .. })
        ));
        assert!(database.exists());
        assert!(!root.join("system/users/0/settings_global.xml").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn existing_atomic_backup_skips_migration_without_reading_state() {
        let root = temporary_root("atomic-backup");
        let user = root.join("system/users/0");
        fs::create_dir_all(&user).unwrap();
        let marker = user.join(SETTINGS_FILE_GLOBAL);
        fs::write(
            marker.with_extension("xml.bak"),
            b"<settings version=\"220\"></settings>",
        )
        .unwrap();
        fs::write(user.join(SETTINGS_FILE_SECURE), b"<settings version=\"220\"></settings>").unwrap();
        let bootstrap = NativeSettingsStateBootstrap::new("BUILD", Arc::new(Crypto), Arc::new(UnusedResources), Arc::new(UnusedResources), Arc::new(DatabaseContext(root.clone())), Arc::new(UnusedResources)).unwrap();
        bootstrap.prepare(&root, 0, true).unwrap();
        assert!(!marker.exists());
        assert!(marker.with_extension("xml.bak").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
