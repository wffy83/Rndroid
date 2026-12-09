// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/am/SettingsToPropertiesMapper.java
// Copyright (C) 2018 The Android Open Source Project

//! Native API-34 `SettingsToPropertiesMapper` in its ActivityManager owner.
//!
//! The mapper owns only observer registrations. Settings values remain in the one
//! `NativeSettingsProvider`, system properties remain in the platform property authority, and
//! callback execution uses existing system-server executors supplied by Integration.

#![allow(missing_docs)]

#[cfg(native_services_image)]
use native_framework::native_binder_process;

use native_async_task_executor::Executor;
use native_binder_process::BinderCallingIdentity;
use native_settings_provider::{
    NativeSettingsProvider, SettingsChange, SettingsChangeListener, SettingsObserverRegistration,
};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub const SYSTEM_PROPERTY_PREFIX: &str = "persist.device_config.";
pub const RESET_PERFORMED_PROPERTY: &str = "device_config.reset_performed";
pub const RESET_RECORD_FILE_PATH: &str = "/data/server_configurable_flags/reset_flags";
pub const SYSTEM_PROPERTY_MAX_VALUE_UTF16_LENGTH: usize = 92;
pub const GLOBAL_SETTINGS_CATEGORY: &str = "global_settings";
pub const NATIVE_FLAGS_HEALTH_CHECK_ENABLED: &str = "native_flags_health_check_enabled";

pub const GLOBAL_SETTINGS: [&str; 1] = [NATIVE_FLAGS_HEALTH_CHECK_ENABLED];

pub const DEVICE_CONFIG_SCOPES: [&str; 29] = [
    "activity_manager_native_boot",
    "camera_native",
    "configuration",
    "connectivity",
    "edgetpu_native",
    "input_native_boot",
    "intelligence_content_suggestions",
    "lmkd_native",
    "media_native",
    "mglru_native",
    "netd_native",
    "nnapi_native",
    "profcollect_native_boot",
    "remote_key_provisioning_native",
    "runtime_native",
    "runtime_native_boot",
    "statsd_native",
    "statsd_native_boot",
    "storage_native_boot",
    "surface_flinger_native_boot",
    "swcodec_native",
    "vendor_system_native",
    "vendor_system_native_boot",
    "virtualization_framework_native",
    "window_manager_native_boot",
    "memory_safety_native_boot",
    "memory_safety_native",
    "hdmi_control",
    "tethering_u_or_later_native",
];

pub trait MapperSystemProperties: Send + Sync + 'static {
    fn get(&self, name: &str) -> Result<String, String>;
    fn set(&self, name: &str, value: &str) -> Result<(), String>;
}

/// Production diagnostics choose API-34's WTF-on-debuggable versus error-on-user severity.
pub trait SettingsToPropertiesDiagnostics: Send + Sync + 'static {
    fn mapping_failure(&self, detail: &str);
}

pub struct NativeSettingsToPropertiesMapperDependencies {
    pub settings: NativeSettingsProvider,
    pub properties: Arc<dyn MapperSystemProperties>,
    /// Existing ContentObserver callback route; the mapper creates no Handler or thread.
    pub global_observer_executor: Arc<dyn Executor>,
    /// Existing shared async executor replacing `AsyncTask.THREAD_POOL_EXECUTOR`.
    pub device_config_executor: Arc<dyn Executor>,
    pub diagnostics: Arc<dyn SettingsToPropertiesDiagnostics>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Lifecycle {
    Stopped,
    Starting,
    Started,
}

struct State {
    generation: u64,
    lifecycle: Lifecycle,
    registrations: Vec<SettingsObserverRegistration>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            generation: 0,
            lifecycle: Lifecycle::Stopped,
            registrations: Vec::new(),
        }
    }
}

pub struct NativeSettingsToPropertiesMapper {
    settings: NativeSettingsProvider,
    properties: Arc<dyn MapperSystemProperties>,
    global_observer_executor: Arc<dyn Executor>,
    device_config_executor: Arc<dyn Executor>,
    diagnostics: Arc<dyn SettingsToPropertiesDiagnostics>,
    reset_record_file: PathBuf,
    lifecycle_transition: Mutex<()>,
    state: Mutex<State>,
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl NativeSettingsToPropertiesMapper {
    pub fn new(dependencies: NativeSettingsToPropertiesMapperDependencies) -> Arc<Self> {
        Self::new_with_reset_record(dependencies, PathBuf::from(RESET_RECORD_FILE_PATH))
    }

    fn new_with_reset_record(
        dependencies: NativeSettingsToPropertiesMapperDependencies,
        reset_record_file: PathBuf,
    ) -> Arc<Self> {
        Arc::new(Self {
            settings: dependencies.settings,
            properties: dependencies.properties,
            global_observer_executor: dependencies.global_observer_executor,
            device_config_executor: dependencies.device_config_executor,
            diagnostics: dependencies.diagnostics,
            reset_record_file,
            lifecycle_transition: Mutex::new(()),
            state: Mutex::new(State::default()),
        })
    }

    /// Called immediately after SettingsProvider publication, at API-34's
    /// `SettingsToPropertiesMapper.start()` point.
    pub fn start(self: &Arc<Self>) -> Result<(), String> {
        // SystemServer calls lifecycle methods on its owner thread. The lock also makes explicit
        // test/integration races obey the same serial order, so `stop()` cannot return while a
        // concurrent start still owns registrations that have not reached `state` yet.
        let _transition = lock_unpoisoned(&self.lifecycle_transition);
        let generation = {
            let mut state = lock_unpoisoned(&self.state);
            if state.lifecycle == Lifecycle::Started {
                return Ok(());
            }
            if state.lifecycle == Lifecycle::Starting {
                return Err("SettingsToPropertiesMapper start is already in progress".to_owned());
            }
            state.generation = state.generation.wrapping_add(1);
            state.lifecycle = Lifecycle::Starting;
            state.generation
        };

        let registrations = match self.register_observers() {
            Ok(registrations) => registrations,
            Err(error) => {
                let mut state = lock_unpoisoned(&self.state);
                if state.generation == generation && state.lifecycle == Lifecycle::Starting {
                    state.lifecycle = Lifecycle::Stopped;
                }
                return Err(error);
            }
        };

        let mut state = lock_unpoisoned(&self.state);
        if state.generation != generation || state.lifecycle != Lifecycle::Starting {
            drop(state);
            drop(registrations);
            return Err("SettingsToPropertiesMapper start was superseded".to_owned());
        }
        state.registrations = registrations;
        state.lifecycle = Lifecycle::Started;
        Ok(())
    }

    /// Releases every observer. A later SettingsProvider reconstruction can call `start()` again.
    pub fn stop(&self) {
        let _transition = lock_unpoisoned(&self.lifecycle_transition);
        let registrations = {
            let mut state = lock_unpoisoned(&self.state);
            state.generation = state.generation.wrapping_add(1);
            state.lifecycle = Lifecycle::Stopped;
            std::mem::take(&mut state.registrations)
        };
        drop(registrations);
    }

    pub fn is_started(&self) -> bool {
        lock_unpoisoned(&self.state).lifecycle == Lifecycle::Started
    }

    fn register_observers(self: &Arc<Self>) -> Result<Vec<SettingsObserverRegistration>, String> {
        let native_reset = self.is_native_flags_reset_performed()?;
        let mut registrations =
            Vec::with_capacity(GLOBAL_SETTINGS.len() + DEVICE_CONFIG_SCOPES.len());

        for setting in GLOBAL_SETTINGS {
            let property = match make_property_name(GLOBAL_SETTINGS_CATEGORY, setting) {
                Some(property) => property,
                None => {
                    self.diagnostics.mapping_failure(&format!(
                        "invalid property name for Global setting {setting:?}"
                    ));
                    continue;
                }
            };
            let listener: Arc<dyn SettingsChangeListener> = Arc::new(GlobalListener {
                owner: Arc::downgrade(self),
                setting: setting.to_owned(),
                property: property.clone(),
            });
            let (registration, initial_value) = self
                .settings
                .observe_global_then_read(setting, self.global_observer_executor.clone(), listener)
                .map_err(|error| format!("observe Global setting {setting:?}: {error}"))?;
            if !native_reset {
                self.set_property(&property, initial_value.as_deref());
            }
            registrations.push(registration);
        }

        for namespace in DEVICE_CONFIG_SCOPES {
            let listener: Arc<dyn SettingsChangeListener> = Arc::new(DeviceConfigListener {
                owner: Arc::downgrade(self),
                namespace: namespace.to_owned(),
            });
            let (registration, _ignored_initial_snapshot) = self
                .settings
                .observe_device_config_then_read(
                    namespace,
                    &[],
                    self.device_config_executor.clone(),
                    listener,
                )
                .map_err(|error| {
                    format!("observe DeviceConfig namespace {namespace:?}: {error}")
                })?;
            registrations.push(registration);
        }
        Ok(registrations)
    }

    fn update_global_property(&self, setting: &str, property: &str) {
        let _identity = BinderCallingIdentity::clear();
        match self.settings.global_get_string(setting) {
            Ok(value) => self.set_property(property, value.as_deref()),
            Err(error) => self.diagnostics.mapping_failure(&format!(
                "read Global setting {setting:?} for property {property:?}: {error}"
            )),
        }
    }

    fn update_device_config_properties(&self, expected_namespace: &str, change: SettingsChange) {
        let _identity = BinderCallingIdentity::clear();
        let SettingsChange::DeviceConfigProperties(properties) = change else {
            return;
        };
        if properties.namespace() != expected_namespace {
            self.diagnostics.mapping_failure(&format!(
                "DeviceConfig listener for {expected_namespace:?} received {:?}",
                properties.namespace()
            ));
            return;
        }
        for (name, value) in properties.values() {
            let Some(property) = make_property_name(properties.namespace(), name) else {
                self.diagnostics.mapping_failure(&format!(
                    "unable to construct system property for {}/{name}",
                    properties.namespace()
                ));
                // API-34 returns from the complete listener callback on the first invalid key.
                return;
            };
            self.set_property(&property, value.as_deref());
        }
    }

    fn set_property(&self, property: &str, value: Option<&str>) {
        let value = match value {
            None => match self.properties.get(property) {
                Ok(current) if current.is_empty() => return,
                Ok(_) => "",
                Err(error) => {
                    self.diagnostics.mapping_failure(&format!(
                        "read property {property:?} before clear: {error}"
                    ));
                    return;
                }
            },
            Some(value)
                if value.encode_utf16().count() > SYSTEM_PROPERTY_MAX_VALUE_UTF16_LENGTH =>
            {
                self.diagnostics.mapping_failure(&format!(
                    "key={property} value={value} exceeds system property max length"
                ));
                return;
            }
            Some(value) => value,
        };
        if let Err(error) = self.properties.set(property, value) {
            self.diagnostics.mapping_failure(&format!(
                "unable to set property {property:?} to {value:?}: {error}"
            ));
        }
    }

    pub fn is_native_flags_reset_performed(&self) -> Result<bool, String> {
        self.properties
            .get(RESET_PERFORMED_PROPERTY)
            .map(|value| value == "true")
    }

    pub fn reset_native_categories(&self) -> Result<Vec<String>, String> {
        if !self.is_native_flags_reset_performed()? {
            return Ok(Vec::new());
        }
        let Some(content) = self.read_reset_record_first_line() else {
            return Ok(Vec::new());
        };
        Ok(parse_reset_native_categories(
            &content,
            self.diagnostics.as_ref(),
        ))
    }

    fn read_reset_record_first_line(&self) -> Option<String> {
        match read_first_line(&self.reset_record_file) {
            Ok(line) => line,
            Err(error) => {
                self.diagnostics.mapping_failure(&format!(
                    "failed to read file {}: {error}",
                    self.reset_record_file.display()
                ));
                None
            }
        }
    }
}

impl Drop for NativeSettingsToPropertiesMapper {
    fn drop(&mut self) {
        let registrations = match self.state.get_mut() {
            Ok(state) => std::mem::take(&mut state.registrations),
            Err(poisoned) => std::mem::take(&mut poisoned.into_inner().registrations),
        };
        drop(registrations);
    }
}

struct GlobalListener {
    owner: Weak<NativeSettingsToPropertiesMapper>,
    setting: String,
    property: String,
}

impl SettingsChangeListener for GlobalListener {
    fn on_change(&self, change: SettingsChange) {
        if !matches!(change, SettingsChange::Global { ref name } if name == &self.setting) {
            return;
        }
        if let Some(owner) = self.owner.upgrade() {
            owner.update_global_property(&self.setting, &self.property);
        }
    }
}

struct DeviceConfigListener {
    owner: Weak<NativeSettingsToPropertiesMapper>,
    namespace: String,
}

impl SettingsChangeListener for DeviceConfigListener {
    fn on_change(&self, change: SettingsChange) {
        if let Some(owner) = self.owner.upgrade() {
            owner.update_device_config_properties(&self.namespace, change);
        }
    }
}

pub fn make_property_name(category: &str, flag: &str) -> Option<String> {
    let property = format!("{SYSTEM_PROPERTY_PREFIX}{category}.{flag}");
    if property.contains("..") || !property.bytes().all(is_valid_property_name_byte) {
        None
    } else {
        Some(property)
    }
}

fn is_valid_property_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-' | b'@' | b':')
}

fn read_first_line(path: &Path) -> Result<Option<String>, String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    let mut reader = BufReader::new(file);
    let mut line = String::new();
    let count = reader
        .read_line(&mut line)
        .map_err(|error| error.to_string())?;
    if count == 0 {
        return Ok(None);
    }
    if line.ends_with('\n') {
        line.pop();
        if line.ends_with('\r') {
            line.pop();
        }
    }
    Ok(Some(line))
}

fn parse_reset_native_categories(
    content: &str,
    diagnostics: &dyn SettingsToPropertiesDiagnostics,
) -> Vec<String> {
    if content.is_empty() {
        return Vec::new();
    }
    let mut property_names = content.split(';').collect::<Vec<_>>();
    while property_names.last() == Some(&"") {
        property_names.pop();
    }
    let mut categories = BTreeSet::new();
    for property_name in property_names {
        let mut segments = property_name.split('.').collect::<Vec<_>>();
        while segments.last() == Some(&"") {
            segments.pop();
        }
        if segments.len() < 3 {
            diagnostics.mapping_failure(&format!(
                "failed to extract category name from property {property_name}"
            ));
            continue;
        }
        categories.insert(segments[2].to_owned());
    }
    categories.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_async_task_executor::{ExecutorError, ExecutorTask};
    use native_handler_runtime::Handler;
    use std::collections::BTreeMap;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct InlineExecutor;

    impl Executor for InlineExecutor {
        fn execute(&self, task: ExecutorTask) -> Result<(), ExecutorError> {
            task();
            Ok(())
        }
    }

    #[derive(Default)]
    struct Properties(Mutex<BTreeMap<String, String>>);

    impl MapperSystemProperties for Properties {
        fn get(&self, name: &str) -> Result<String, String> {
            Ok(self
                .0
                .lock()
                .unwrap()
                .get(name)
                .cloned()
                .unwrap_or_default())
        }

        fn set(&self, name: &str, value: &str) -> Result<(), String> {
            self.0
                .lock()
                .unwrap()
                .insert(name.to_owned(), value.to_owned());
            Ok(())
        }
    }

    #[derive(Default)]
    struct Diagnostics(Mutex<Vec<String>>);

    impl SettingsToPropertiesDiagnostics for Diagnostics {
        fn mapping_failure(&self, detail: &str) {
            self.0.lock().unwrap().push(detail.to_owned());
        }
    }

    fn temporary_root(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "native-settings-properties-{name}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(root.join("system/users/0")).unwrap();
        root
    }

    fn with_test_looper(test: impl FnOnce(&native_handler_runtime::Looper) + Send + 'static) {
        std::thread::spawn(move || {
            let looper = native_handler_runtime::Looper::prepare_current_thread().unwrap();
            test(&looper);
        })
        .join()
        .unwrap();
    }

    #[test]
    fn mapping_lifecycle_updates_and_clears_without_initial_config_replay() {
        with_test_looper(|looper| {
            let root = temporary_root("lifecycle");
            fs::write(
                root.join("system/users/0/settings_global.xml"),
                br#"<settings version="220"><setting id="1" name="native_flags_health_check_enabled" value="1" package="android" /></settings>"#,
            )
            .unwrap();
            let settings = NativeSettingsProvider::open_for_data_root(&root).unwrap();
            settings
                .attach_provider_handler(Handler::new(looper))
                .unwrap();
            let properties = Arc::new(Properties::default());
            let diagnostics = Arc::new(Diagnostics::default());
            let mapper = NativeSettingsToPropertiesMapper::new_with_reset_record(
                NativeSettingsToPropertiesMapperDependencies {
                    settings: settings.clone(),
                    properties: properties.clone(),
                    global_observer_executor: Arc::new(InlineExecutor),
                    device_config_executor: Arc::new(InlineExecutor),
                    diagnostics,
                },
                root.join("reset_flags"),
            );
            mapper.start().unwrap();
            assert_eq!(
                properties
                    .get("persist.device_config.global_settings.native_flags_health_check_enabled")
                    .unwrap(),
                "1"
            );
            assert_eq!(
                properties
                    .get("persist.device_config.lmkd_native.flag")
                    .unwrap(),
                ""
            );

            settings
                .device_config_put_string("lmkd_native", "flag", Some("on"), false, "android")
                .unwrap();
            assert_eq!(
                properties
                    .get("persist.device_config.lmkd_native.flag")
                    .unwrap(),
                "on"
            );
            settings
                .device_config_delete_string("lmkd_native", "flag", "android")
                .unwrap();
            assert_eq!(
                properties
                    .get("persist.device_config.lmkd_native.flag")
                    .unwrap(),
                ""
            );

            mapper.stop();
            settings
                .device_config_put_string("lmkd_native", "flag", Some("after"), false, "android")
                .unwrap();
            assert_eq!(
                properties
                    .get("persist.device_config.lmkd_native.flag")
                    .unwrap(),
                ""
            );
            fs::remove_dir_all(root).unwrap();
        });
    }

    #[test]
    fn reset_categories_and_property_validation_match_api34() {
        let diagnostics = Diagnostics::default();
        assert_eq!(
            parse_reset_native_categories(
                "persist.device_config.category1.flag;persist.device_config.category2.flag;persist.device_config.category2.other",
                &diagnostics,
            ),
            vec!["category1".to_owned(), "category2".to_owned()]
        );
        assert_eq!(
            make_property_name("test_category", "test_flag").as_deref(),
            Some("persist.device_config.test_category.test_flag")
        );
        assert_eq!(make_property_name("test_category!!!", "test_flag"), None);
        assert_eq!(make_property_name("test_category", ".test_flag"), None);
    }
}
