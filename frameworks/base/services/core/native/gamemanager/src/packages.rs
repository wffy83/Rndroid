// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! GameManagerService's PackageManager/DeviceConfig reads for game configuration.

use super::{configuration::{AppInterventions, GamePackageConfiguration}, GameManagerService};
use native_device_config_read::DeviceConfigInterface;
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::{
    native_binder_failure_sdk::status_to_callback_failure,
    native_bundle::{self as bundle, ProjectedMetadataValue},
    native_context_impl::NativeContextPackageManager,
    native_handler_runtime::CallbackFailure,
    native_log_output::{self as log, SYSTEM},
    native_log_wtf::LogPrintFailure,
    native_package_client::{ApplicationInfo, ServiceMetaData},
    native_system_resources_client::{ResourceReadError, XmlResourceParser},
    native_throwable_sdk::{self as failure, CatchMembership},
};

mod styleable {
    include!(concat!(env!("OUT_DIR"), "/game_mode_config_styleable.rs"));
}

const TAG: &str = "GameManagerService";
const CATEGORY_GAME: i32 = 0;
const MATCH_ALL: i64 = 0x0002_0000;
const GET_META_DATA: i64 = 0x80;
const GAME_MODE_CONFIG: &str = "android.game_mode_config";

/// The original DeviceConfig namespace used for individual packages and its change listener.
pub const GAME_OVERLAY: &str = "game_overlay";

/// Inputs retained by the original GameManagerService constructor.
/// - PackageManager / member / original Context's cached manager / service and accepted callbacks.
/// - DeviceConfig / member / shared Settings Config source / service and accepted callbacks.
pub struct GamePackages {
    package_manager: NativeContextPackageManager,
    device_config: SystemServerDeviceConfig,
}

impl GamePackages {
    /// Retains the PackageManager and DeviceConfig sources supplied by the system Context.
    pub fn new(package_manager: NativeContextPackageManager,
        device_config: SystemServerDeviceConfig) -> Self {
        Self { package_manager, device_config }
    }

    pub(crate) fn device_config(&self) -> &SystemServerDeviceConfig { &self.device_config }

    /// Original isPackageGame, including the quiet NameNotFound case and MATCH_ALL.
    pub fn is_game(&self, package: &str, user: i32) -> Result<bool, CallbackFailure> {
        Ok(self.game_classification(package, user)?.unwrap_or(false))
    }

    pub(crate) fn game_classification(&self, package: &str, user: i32)
        -> Result<Option<bool>, CallbackFailure> {
        self.package_manager.full_application_info_as_user(package, MATCH_ALL, user)
            .map(|info| info.map(|info| info.category == CATEGORY_GAME))
            .map_err(status_to_callback_failure)
    }

    pub(crate) fn uid(&self, package: &str, user: i32) -> Result<Option<i32>, CallbackFailure> {
        self.package_manager.package_uid_for_user(Some(package), user).map_err(package_failure)
    }

    pub(crate) fn packages_for_uid(&self, uid: i32) -> Result<Option<Vec<String>>, CallbackFailure> {
        self.package_manager.packages_for_uid(uid).map_err(package_failure)
    }

    /// Original installed PackageInfo traversal for POPULATE_GAME_MODE_SETTINGS.
    pub fn installed_games(&self, user: i32) -> Result<Vec<String>, CallbackFailure> {
        Ok(self.package_manager.installed_package_infos_as_user(0, user)?.into_iter()
            .filter(|package| package.applicationInfo.as_ref()
                .is_some_and(|app| app.category == CATEGORY_GAME))
            .map(|package| package.packageName).collect())
    }

    /// Rebuilds mConfigs under the original mDeviceConfigLock after the caller selects packages.
    /// The SettingsHandler's mode reconciliation and intervention effects follow this step.
    pub fn refresh_configurations(&self, service: &GameManagerService, packages: &[String],
        user: i32) -> Result<(), CallbackFailure> {
        let _monitor = service.config_monitor.enter();
        for package in packages {
            let app = match self.package_manager.full_application_info_as_user(package, GET_META_DATA, user)
                .map_err(status_to_callback_failure)? {
                Some(info) => self.interventions_from_application(package, &info)?,
                None => {
                    log::verbose(SYSTEM, TAG, "Failed to get package metadata");
                    AppInterventions::default()
                }
            };
            let overlay = self.device_config.get_string(GAME_OVERLAY, package)
                .map_err(status_to_callback_failure)?;
            let config = GamePackageConfiguration::from_device_config(package, app, overlay.as_deref())?;
            service.update_package_configuration(package.clone(), config);
        }
        Ok(())
    }

    fn interventions_from_application(&self, package: &str, info: &ApplicationInfo)
        -> Result<AppInterventions, CallbackFailure> {
        let Some(metadata) = &info.metadata else {
            report_missing_xml(package);
            return Ok(AppInterventions::default());
        };
        let value = |key| metadata_value(metadata, key);
        let xml_id = bundle::projected_metadata_get_int(Some(GAME_MODE_CONFIG), value(GAME_MODE_CONFIG)?)
            .map_err(LogPrintFailure::into_callback_failure)? as u32;
        if xml_id != 0 {
            let paths = info.resources.as_ref().ok_or_else(|| CallbackFailure::new(
                std::io::Error::other("Package metadata lost its ApplicationInfo resources")))?;
            let parser = self.package_manager.xml_for_resolved_application(&info.packageName, xml_id, paths)
                .map_err(|error| error.into_callback_failure())?;
            if let Some(mut parser) = parser {
                let result = read_intervention_xml(&self.package_manager, package, &mut parser);
                parser.close();
                return match result {
                    Err(error) if [CatchMembership::NameNotFound, CatchMembership::XmlPullParser,
                        CatchMembership::IOException].iter().any(|kind|
                            failure::has_catch_membership(&error, *kind)) => {
                        log::error(SYSTEM, TAG, &format!("Error while parsing XML meta-data for {GAME_MODE_CONFIG}"));
                        Ok(AppInterventions::default())
                    }
                    result => result,
                };
            }
        }
        report_missing_xml(package);
        let boolean = |key, default| {
            bundle::projected_metadata_get_boolean(Some(key), value(key)?, default)
                .map_err(LogPrintFailure::into_callback_failure)
        };
        Ok(AppInterventions {
            performance_overridden: boolean("com.android.app.gamemode.performance.enabled", false)?,
            battery_overridden: boolean("com.android.app.gamemode.battery.enabled", false)?,
            allow_downscale: boolean("com.android.graphics.intervention.wm.allowDownscale", true)?,
            allow_angle: boolean("com.android.graphics.intervention.angle.allowAngle", true)?,
            ..Default::default()
        })
    }
}

fn report_missing_xml(package: &str) {
    log::verbose(SYSTEM, TAG, &format!("No {GAME_MODE_CONFIG} meta-data found for package {package}"));
}

fn package_failure(status: binder::Status) -> CallbackFailure {
    use native_framework::native_binder_death;
    let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
        native_binder_death::remote_exception::rethrow_from_system_server(status)
    } else { status };
    status_to_callback_failure(status)
}

fn metadata_value<'a>(metadata: &'a [Option<ServiceMetaData>], key: &str)
    -> Result<ProjectedMetadataValue<'a>, CallbackFailure> {
    let Some(entry) = metadata.iter().flatten().find(|entry| entry.name == key) else {
        return Ok(ProjectedMetadataValue::Absent);
    };
    Ok(match entry.kind {
        0 => ProjectedMetadataValue::String(&entry.text),
        1 => ProjectedMetadataValue::Boolean(entry.bits != 0),
        2 => ProjectedMetadataValue::Integer(entry.bits as i32),
        3 => ProjectedMetadataValue::FloatBits(entry.bits as u32),
        4 => ProjectedMetadataValue::Resource(entry.bits as u32),
        _ => return Err(CallbackFailure::new(std::io::Error::other("Invalid Package metadata type"))),
    })
}

fn read_intervention_xml(manager: &NativeContextPackageManager, package: &str,
    parser: &mut XmlResourceParser) -> Result<AppInterventions, CallbackFailure> {
    use styleable::*;

    // The original loads a separate Resources reference by package name for obtainAttributes.
    let resources = manager.resources_for_application(package)?;
    let start = loop {
        let event = parser.next_event_classified().map_err(ResourceReadError::into_callback_failure)?;
        if matches!(event.event_type, 1 | 2) { break event; }
    };
    if start.name.as_deref() != Some("game-mode-config") {
        log::warning(SYSTEM, TAG, "Meta-data does not start with game-mode-config tag");
        return Ok(AppInterventions::default());
    }

    let mut array = resources.obtain_attributes_classified(parser, &GAMEMODECONFIG)?;
    let config = AppInterventions {
        performance_overridden: array.get_boolean_classified(GAMEMODECONFIG_SUPPORTSPERFORMANCEGAMEMODE, false)?,
        battery_overridden: array.get_boolean_classified(GAMEMODECONFIG_SUPPORTSBATTERYGAMEMODE, false)?,
        allow_downscale: array.get_boolean_classified(GAMEMODECONFIG_ALLOWGAMEDOWNSCALING, true)?,
        allow_angle: array.get_boolean_classified(GAMEMODECONFIG_ALLOWGAMEANGLEDRIVER, true)?,
        allow_fps_override: array.get_boolean_classified(GAMEMODECONFIG_ALLOWGAMEFPSOVERRIDE, true)?,
    };
    array.recycle_classified()?;
    Ok(config)
}
