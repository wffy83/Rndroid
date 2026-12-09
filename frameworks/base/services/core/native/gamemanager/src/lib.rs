// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! GameManagerService's configuration and per-user Settings authority.
//!
//! Its lifecycle, Binder surface and intervention producers must share this
//! same instance. Construction alone neither publishes nor marks it started.

#[cfg(not(native_services_image))]
extern crate self as native_game_manager_service;
#[cfg(not(native_services_image))]
extern crate native_game_manager_internal;
#[cfg(not(native_services_image))]
extern crate native_power_manager_internal_client;
#[cfg(not(native_services_image))]
extern crate native_service_thread;

pub mod configuration;
pub mod packages;
pub mod runtime;
mod api;
mod binder_service;
mod interventions;
mod listeners;
mod receivers;
mod settings;
mod stats;

use configuration::{DEFAULT_SCALING, GamePackageConfiguration, STANDARD};
use native_framework::{native_handler_runtime::CallbackFailure, native_local_services,
    native_log_output::{self as log, SYSTEM}, native_monitor_client::Monitor, native_throwable_sdk};
use crate::native_game_manager_internal::{NAME, ResolutionScalingFactor};
use settings::GameManagerSettings;
use std::{collections::BTreeMap, ffi::c_void, path::Path,
    sync::{Arc, Mutex, PoisonError}};

/// Original GameManagerService state shared by the lifecycle and local queries.
pub struct GameManagerService {
    // Original mLock is also used when the settings Handler writes a user's file.
    settings_monitor: Monitor,
    settings: Mutex<BTreeMap<i32, Arc<GameManagerSettings>>>,
    // Original mDeviceConfigLock; no Settings call runs with this storage borrowed.
    config_monitor: Monitor,
    configs: Mutex<BTreeMap<String, Arc<GamePackageConfiguration>>>,
}

impl GameManagerService {
    /// Creates the state before the lifecycle registers or publishes it.
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            settings_monitor: Monitor::new(),
            settings: Mutex::new(BTreeMap::new()),
            config_monitor: Monitor::new(),
            configs: Mutex::new(BTreeMap::new()),
        })
    }

    /// Original onUserStarting settings portion before scheduling population.
    pub fn read_user_settings(&self, user: i32, user_de_dir: &Path) -> Result<(), CallbackFailure> {
        let _monitor = self.settings_monitor.enter();
        if !self.settings.lock().unwrap_or_else(PoisonError::into_inner).contains_key(&user) {
            let settings = Arc::new(GameManagerSettings::new(user_de_dir)?);
            self.settings.lock().unwrap_or_else(PoisonError::into_inner)
                .insert(user, settings.clone());
            settings.read_persistent_data()?;
        }
        Ok(())
    }

    /// SettingsHandler.WRITE_SETTINGS reads the map and writes while mLock is held.
    pub fn write_user_settings(&self, user: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.settings_monitor.enter();
        let settings = self.settings.lock().unwrap_or_else(PoisonError::into_inner)
            .get(&user).cloned();
        if let Some(settings) = settings {
            settings.write_persistent_data()?;
        }
        Ok(())
    }

    /// SettingsHandler.REMOVE_SETTINGS removes the record before its final write.
    pub fn remove_user_settings(&self, user: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.settings_monitor.enter();
        let settings = self.settings.lock().unwrap_or_else(PoisonError::into_inner).remove(&user);
        if let Some(settings) = settings {
            settings.write_persistent_data()?;
        }
        Ok(())
    }

    /// Commits one actual DeviceConfig/Package result, following the original
    /// active-config check at the population point.
    pub fn update_package_configuration(&self, package: String, configuration: GamePackageConfiguration) {
        let retired = {
            let _monitor = self.config_monitor.enter();
            let mut configs = self.configs.lock().unwrap_or_else(PoisonError::into_inner);
            if configuration.is_active() {
                configs.insert(package, Arc::new(configuration))
            } else {
                configs.remove(&package)
            }
        };
        drop(retired);
    }

    /// Reads the original user's saved selection with the Android 14 default.
    pub fn game_mode_from_settings(&self, package: &str, user: i32) -> i32 {
        let _monitor = self.settings_monitor.enter();
        let settings = self.settings.lock().unwrap_or_else(PoisonError::into_inner)
            .get(&user).cloned();
        if let Some(settings) = settings {
            return settings.game_mode(package);
        }
        log::debug(SYSTEM, "GameManagerService", &format!(
            "User ID '{user}' does not have a Game Mode selected for package: '{package}'"));
        STANDARD
    }

    /// Original getConfig plus getGameModeConfiguration for one selected mode.
    /// A stored override of that mode wins, including its valid -1 sentinel,
    /// while other modes retain the same selected DeviceConfig values.
    pub fn resolution_scaling_for_mode(&self, package: &str, mode: i32, user: i32) -> f32 {
        let base = self.base_config(package);
        let override_mode = {
            let _monitor = self.settings_monitor.enter();
            let settings = self.settings.lock().unwrap_or_else(PoisonError::into_inner)
                .get(&user).cloned();
            settings.and_then(|settings| settings.mode_override(package, mode))
        };
        override_mode.map(|config| config.scaling).or_else(|| base.as_ref()
            .and_then(|config| config.mode_configuration(mode)).map(|config| config.scaling))
            .unwrap_or(DEFAULT_SCALING)
    }

    fn base_config(&self, package: &str) -> Option<Arc<GamePackageConfiguration>> {
        let _monitor = self.config_monitor.enter();
        self.configs.lock().unwrap_or_else(PoisonError::into_inner).get(package).cloned()
    }

    fn config_for_user(&self, package: &str, user: i32) -> Option<Arc<GamePackageConfiguration>> {
        let base = self.base_config(package);
        let override_config = {
            let _monitor = self.settings_monitor.enter();
            self.settings.lock().unwrap_or_else(PoisonError::into_inner).get(&user)
                .and_then(|settings| settings.config_override(package))
        };
        match (base, override_config) {
            (base, None) => base,
            (None, Some(override_config)) => Some(Arc::new(override_config)),
            (Some(base), Some(override_config)) => Some(Arc::new(base.with_override(&override_config))),
        }
    }

    /// Original publication point, after the Lifecycle has published the Binder.
    pub fn publish_local_service(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let duplicate = unsafe {
            native_local_services::add_service_owned(NAME, self.clone(),
                std::ptr::addr_of!(RESOLUTION_SCALING_FACTOR).cast())
        };
        if duplicate == 0 {
            Ok(())
        } else {
            let message: Vec<u16> = "Overriding service registration".encode_utf16().collect();
            Err(native_throwable_sdk::illegal_state_message(Some(&message)))
        }
    }
}

static RESOLUTION_SCALING_FACTOR: ResolutionScalingFactor = resolution_scaling_factor;

unsafe fn resolution_scaling_factor(context: *mut c_void, package: Option<&[u16]>, user: i32)
    -> Result<f32, CallbackFailure> {
    let service = &*context.cast::<GameManagerService>();
    let Some(package) = package.and_then(|units| String::from_utf16(units).ok()) else {
        return Ok(DEFAULT_SCALING); // No valid package key can match this String.
    };
    let mode = service.game_mode_from_settings(&package, user);
    Ok(service.resolution_scaling_for_mode(&package, mode, user))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::configuration::{AppInterventions, BATTERY, CUSTOM, GameModeConfiguration,
        PERFORMANCE, UNSUPPORTED};
    use std::{fs, path::PathBuf};

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new(sample: &str) -> Self {
            let path = PathBuf::from(format!(
                "/data/local/tmp/native-game-manager-{}-{sample}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn test_intervention_allow_downscale_false() {
        let configuration = GamePackageConfiguration::from_device_config(
            "com.android.app1", AppInterventions { allow_downscale: false, ..Default::default() },
            Some("mode=2,downscaleFactor=0.5,fps=90"),
        ).unwrap();
        let performance = configuration.mode_configuration(PERFORMANCE).unwrap();
        assert_eq!(performance.scaling, DEFAULT_SCALING);
        assert_eq!(performance.fps, "90");
    }

    #[test]
    fn test_package_manager_non_game_category_and_requested_metadata() {
        // GameManagerServiceTests' non-game predicate, using the running Package
        // authority and the installed SystemUI manifest for the Binder regression.
        let package_manager = native_framework::native_package_client::NativePackageClient::connect()
            .unwrap().unwrap();
        let name = "com.android.systemui";
        let listed = package_manager.installed_package_infos(0, 0).unwrap()
            .into_iter().find(|package| package.packageName == name).unwrap();
        let single = package_manager.application_info_original(name, 0x20000, 0).unwrap().unwrap();
        assert_eq!(listed.applicationInfo.unwrap().category, single.category);
        assert_ne!(single.category, 0);
        assert!(single.metadata.is_none());
        let with_metadata = package_manager.application_info_original(name, 0x80, 0)
            .unwrap().unwrap();
        assert_eq!(with_metadata.category, single.category);
        assert_eq!(with_metadata.resources.unwrap().packageName, name);
        assert!(with_metadata.metadata.unwrap().iter().flatten().any(|entry|
            entry.name == "com.google.android.backup.api_key" && entry.kind == 0));
    }

    #[test]
    fn test_game_manager_service_non_game_round_trip() {
        use binder::binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION};
        use native_framework::native_binder_death::proxy;

        let service = binder::get_service("game").expect("SystemServer published GameManagerService");
        let descriptor: Vec<u16> = "android.app.IGameManagerService".encode_utf16().collect();
        let package: Vec<u16> = "com.android.systemui".encode_utf16().collect();
        let call = |index, read: fn(&BorrowedParcel<'_>) -> i32| {
            let response = proxy::transact_with_descriptor_typed(&service, &descriptor,
                FIRST_CALL_TRANSACTION + index, 0, true, |mut data| {
                    proxy::write_string16(&mut data, Some(&package))?;
                    proxy::write_int(&mut data, 0)
                }).unwrap();
            assert!(response.handled);
            let reply = response.parcel.unwrap();
            let reply = reply.borrowed_ref();
            proxy::read_exception(&reply).unwrap();
            let value = read(&reply);
            assert_eq!(reply.get_data_position(), reply.get_data_size());
            value
        };
        assert_eq!(call(0, proxy::read_int), UNSUPPORTED);
        assert_eq!(call(2, proxy::read_int), 0); // empty available mode array
        assert_eq!(call(3, proxy::read_int), 0); // ANGLE disabled
        assert_eq!(call(6, proxy::read_int), 0); // absent GameModeInfo
    }

    #[test]
    fn test_verify_intervention_list() {
        use super::interventions::{append_interventions, InterventionFile};
        let directory = TestDirectory::new("intervention-list");
        let file = InterventionFile::new(&directory.0).unwrap();
        let package = "com.android.app2";
        let config = GamePackageConfiguration::from_device_config(package, AppInterventions::default(),
            Some("mode=2,downscaleFactor=0.5,fps=90:mode=3,downscaleFactor=0.5,fps=60")).unwrap();
        file.write(|| {
            let mut value = String::new();
            append_interventions(&mut value, package, 10_002, STANDARD, &config);
            Ok(value)
        }).unwrap();
        let value = fs::read_to_string(directory.0.join("system/game_mode_intervention.list")).unwrap();
        assert_eq!(value, concat!("com.android.app2\t10002\t1\t2\tangle=0,scaling=0.5,fps=90\t",
            "3\tangle=0,scaling=0.5,fps=60\t\n"));
    }

    #[test]
    fn test_persist_configuration_and_resolve_selected_user() {
        use crate::native_game_manager_internal::GameManagerInternal;
        let directory = TestDirectory::new("settings");
        let user = 10;
        let package = "com.android.app1";
        let settings = GameManagerSettings::new(&directory.0).unwrap();
        assert!(!settings.read_persistent_data().unwrap());
        settings.set_game_mode(package.to_owned(), PERFORMANCE);
        settings.set_game_mode("com.android.legacy".to_owned(), UNSUPPORTED);
        settings.set_mode_override(package, PERFORMANCE, GameModeConfiguration {
            scaling: 0.5,
            fps: "60".to_owned(),
            use_angle: true,
            loading_boost_duration: 1000,
        });
        settings.write_persistent_data().unwrap();

        let service = GameManagerService::new();
        service.read_user_settings(user, &directory.0).unwrap();
        service.update_package_configuration(package.to_owned(),
            GamePackageConfiguration::from_device_config(package, AppInterventions::default(),
                Some("mode=2,downscaleFactor=0.7:mode=3,downscaleFactor=0.8")).unwrap());
        assert_eq!(service.game_mode_from_settings("com.android.legacy", user), STANDARD);
        assert_eq!(service.resolution_scaling_for_mode(package, BATTERY, user), 0.8);
        assert_eq!(service.resolution_scaling_for_mode(package, CUSTOM, user), DEFAULT_SCALING);
        {
            let users = service.settings.lock().unwrap();
            let actual = users[&user].mode_override(package, PERFORMANCE).unwrap();
            assert_eq!((actual.fps.as_str(), actual.use_angle, actual.loading_boost_duration),
                ("60", true, 1000));
        }
        service.publish_local_service().unwrap();
        let client = GameManagerInternal::get().unwrap();
        let package_units: Vec<u16> = package.encode_utf16().collect();
        assert_eq!(client.resolution_scaling_factor(Some(&package_units), user).unwrap(), 0.5);
        assert_eq!(client.resolution_scaling_factor(Some(&package_units), 11).unwrap(), DEFAULT_SCALING);
    }
}
