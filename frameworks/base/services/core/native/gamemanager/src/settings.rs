// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 GameManagerSettings. The service's mLock protects this per-user state.
use super::configuration::{GameModeConfiguration, GamePackageConfiguration, STANDARD, UNSUPPORTED};
use native_framework::{
    native_atomic_file::AtomicFile,
    native_file_utils,
    native_handler_runtime::CallbackFailure,
    native_intent::java_string_hash_code,
    native_log_output::{self as log, SYSTEM},
    native_log_wtf,
    native_xml::{self, Element, Event, ResolvedReader, serializer::ResolvedSerializer},
};
use std::{collections::{BTreeMap, BTreeSet}, fs, io, path::Path, sync::{Mutex, PoisonError}};

const TAG: &str = "GameManagerService_GameManagerSettings";
const FILENAME: &str = "game-manager-service.xml";

pub struct GameManagerSettings {
    file: Mutex<AtomicFile>,
    data: Mutex<SettingsData>,
}

#[derive(Clone, Default)]
struct SettingsData {
    modes: BTreeMap<String, i32>,
    overrides: BTreeMap<String, GamePackageConfiguration>,
}

impl GameManagerSettings {
    /// File construction and directory mode match the per-user DE owner.
    pub fn new(data_dir: &Path) -> Result<Self, CallbackFailure> {
        let directory = data_dir.join("system");
        let _ = fs::create_dir_all(&directory); // File.mkdirs returns a boolean.
        let units = path_units(&directory)?;
        let _ = native_file_utils::set_permissions(&units, 0o775, -1, -1)
            .map_err(permissions_failure)?;
        let file = AtomicFile::from_native_path(&directory.join(FILENAME)).map_err(atomic_failure)?;
        Ok(Self { file: Mutex::new(file), data: Mutex::new(SettingsData::default()) })
    }

    pub fn game_mode(&self, package: &str) -> i32 {
        match self.data.lock().unwrap_or_else(PoisonError::into_inner).modes.get(package).copied() {
            Some(mode) if mode != UNSUPPORTED => mode,
            _ => STANDARD,
        }
    }

    pub fn set_game_mode(&self, package: String, mode: i32) {
        self.data.lock().unwrap_or_else(PoisonError::into_inner).modes.insert(package, mode);
    }

    /// A short borrow of the original settings state under GameManager's monitor.
    pub fn config_override(&self, package: &str) -> Option<GamePackageConfiguration> {
        self.data.lock().unwrap_or_else(PoisonError::into_inner).overrides.get(package).cloned()
    }

    pub fn mode_override(&self, package: &str, mode: i32) -> Option<GameModeConfiguration> {
        self.data.lock().unwrap_or_else(PoisonError::into_inner).overrides.get(package)
            .and_then(|configuration| configuration.mode_configuration(mode)).cloned()
    }

    pub fn update_mode_override<T>(&self, package: &str, mode: i32,
        update: impl FnOnce(&mut GameModeConfiguration) -> T) -> T {
        let mut data = self.data.lock().unwrap_or_else(PoisonError::into_inner);
        update(data.overrides.entry(package.to_owned()).or_default().modes.entry(mode).or_default())
    }

    pub fn remove_game(&self, package: &str) {
        let mut data = self.data.lock().unwrap_or_else(PoisonError::into_inner);
        data.modes.remove(package);
        data.overrides.remove(package);
    }

    #[cfg(test)]
    pub fn set_mode_override(&self, package: &str, mode: i32, config: GameModeConfiguration) {
        self.update_mode_override(package, mode, |stored| *stored = config);
    }

    /// Preserve the original prefix on parse failure. The mode map is cleared
    /// before file existence is read; previously held overrides remain until
    /// their whole valid package element commits a replacement.
    pub fn read_persistent_data(&self) -> Result<bool, CallbackFailure> {
        self.data.lock().unwrap_or_else(PoisonError::into_inner).modes.clear();
        if !self.file.lock().unwrap_or_else(PoisonError::into_inner).exists().map_err(atomic_failure)? {
            log::verbose(SYSTEM, TAG, "Settings file doesn't exist, skip reading");
            return Ok(false);
        }
        let result = (|| {
            let file = self.file.lock().unwrap_or_else(PoisonError::into_inner)
                .open_read().map_err(atomic_failure)?;
            let mut reader = ResolvedReader::resolve_pull_parser(&file.0).map_err(xml_failure)?;
            let root = loop {
                match reader.next_event().map_err(xml_failure)? {
                    Event::Start(root) => break root,
                    Event::EndDocument => {
                        malformed("No start tag found in game manager settings")?;
                        return Ok(false);
                    }
                    _ => {}
                }
            };
            while let Some(element) = next_child(&mut reader, root.depth)? {
                if element.name == "package" {
                    self.read_package(&mut reader, element)?;
                } else {
                    skip_current_tag(&mut reader, element.depth)?;
                    log::warning(SYSTEM, TAG, &format!(
                        "Unknown element under packages tag: {} with type: 2", element.name));
                }
            }
            Ok(true)
        })();
        match result {
            Err(failure) if is_xml_or_io_failure(&failure) => {
                report_file_failure("Error reading game manager settings", failure)?;
                Ok(false)
            }
            result => result,
        }
    }

    fn read_package(&self, reader: &mut ResolvedReader, element: Element)
        -> Result<(), CallbackFailure> {
        let Some(name) = element.string("name") else {
            malformed("No package name found in package tag")?;
            return skip_current_tag(reader, element.depth);
        };
        if let Ok(mode) = element.strict_integer_exception("gameMode") {
            self.data.lock().unwrap_or_else(PoisonError::into_inner).modes.insert(name.clone(), mode);
        } else {
            log::verbose(SYSTEM, TAG, &format!("No game mode selected by user for package{name}"));
        }
        let mut configuration = GamePackageConfiguration::default();
        while let Some(child) = next_child(reader, element.depth)? {
            if child.name == "gameModeConfig" {
                read_mode(&child, &mut configuration)?;
            } else {
                skip_current_tag(reader, child.depth)?;
                log::warning(SYSTEM, TAG, &format!(
                    "Unknown element under package tag: {} with type: 2", child.name));
            }
        }
        if !configuration.modes.is_empty() {
            self.data.lock().unwrap_or_else(PoisonError::into_inner).overrides.insert(name, configuration);
        }
        Ok(())
    }

    pub fn write_persistent_data(&self) -> Result<(), CallbackFailure> {
        let settings = self.data.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let mut file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        let mut output = None;
        let result = (|| {
            output = Some(file.start_write(0).map_err(atomic_failure)?);
            {
                let file = output.as_mut().expect("original output assigned before serialization");
                let mut xml = ResolvedSerializer::new(file).map_err(serializer_failure)?;
                settings.write_xml(&mut xml).map_err(serializer_failure)?;
            }
            file.finish_write(output.as_ref()).map_err(atomic_failure)?;
            // The source passes AtomicFile.toString(), with the wrapping
            // AtomicFile[...] text, and ignores its returned errno.
            let _ = native_file_utils::set_permissions(&file.to_string_units(), 0o660, -1, -1)
                .map_err(permissions_failure)?;
            Ok(())
        })();
        match result {
            Err(error) if native_framework::native_throwable_sdk::has_catch_membership(
                &error, native_framework::native_throwable_sdk::CatchMembership::IOException) => {
                file.fail_write(output.as_ref()).map_err(atomic_failure)?;
                drop(file);
                report_file_failure("Unable to write game manager service settings, current changes will be lost at reboot", error)
            }
            result => result,
        }
    }
}

impl SettingsData {
    fn write_xml(&self, xml: &mut ResolvedSerializer<'_>)
        -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        xml.start_document_with_indent(true)?;
        xml.start_tag("packages")?;
        let names: BTreeSet<_> = self.modes.keys().chain(self.overrides.keys()).collect();
        let mut names: Vec<_> = names.into_iter().collect();
        names.sort_by_key(|name| java_string_hash_code(name));
        for name in names {
            xml.start_tag("package")?;
            xml.attribute("name", name)?;
            if let Some(mode) = self.modes.get(name) {
                xml.attribute_int("gameMode", *mode)?;
            }
            if let Some(configuration) = self.overrides.get(name) {
                for mode in configuration.available_modes() {
                    if let Some(config) = configuration.mode_configuration(mode) {
                        xml.start_tag("gameModeConfig")?;
                        xml.attribute_int("gameMode", mode)?;
                        xml.attribute_boolean("useAngle", config.use_angle)?;
                        xml.attribute("fps", &config.fps)?;
                        xml.attribute_float("scaling", config.scaling)?;
                        xml.attribute_int("loadingBoost", config.loading_boost_duration)?;
                        xml.end_tag("gameModeConfig")?;
                    }
                }
            }
            xml.end_tag("package")?;
        }
        xml.end_tag("packages")?;
        xml.end_document()
    }
}

fn read_mode(element: &Element, configuration: &mut GamePackageConfiguration)
    -> Result<(), CallbackFailure> {
    let mode = match element.strict_integer_exception("gameMode") {
        Ok(mode) => mode,
        Err(error) => return report_file_failure(&format!("Invalid game mode value in config tag: {}",
            element.string("gameMode").as_deref().unwrap_or("null")), xml_failure(error)),
    };
    let configuration: &mut GameModeConfiguration = configuration.modes.entry(mode).or_default();
    if let Some(value) = element.optional_float("scaling") {
        configuration.scaling = value;
    } else if let Some(value) = element.string("scaling") {
        malformed(&format!("Invalid scaling value in config tag: {value}"))?;
    }
    configuration.fps = element.string("fps").unwrap_or_default();
    match element.strict_boolean_exception("useAngle") {
        Ok(value) => configuration.use_angle = value,
        Err(error) => {
            if let Some(raw) = element.string("useAngle") {
                report_file_failure(&format!("Invalid useAngle value in config tag: {raw}"), xml_failure(error))?;
            }
        }
    }
    match element.strict_integer_exception("loadingBoost") {
        Ok(value) => configuration.loading_boost_duration = value,
        Err(error) => {
            if let Some(raw) = element.string("loadingBoost") {
                report_file_failure(&format!("Invalid loading boost in config tag: {raw}"), xml_failure(error))?;
            }
        }
    }
    Ok(())
}

fn next_child(reader: &mut ResolvedReader, depth: usize) -> Result<Option<Element>, CallbackFailure> {
    loop {
        match reader.next_event().map_err(xml_failure)? {
            Event::Start(child) => return Ok(Some(child)),
            Event::End { depth: end, .. } if end <= depth => return Ok(None),
            Event::EndDocument => return Ok(None),
            _ => {}
        }
    }
}

fn skip_current_tag(reader: &mut ResolvedReader, depth: usize) -> Result<(), CallbackFailure> {
    while next_child(reader, depth)?.is_some() {}
    Ok(())
}

pub(super) fn path_units(path: &Path) -> Result<Vec<u16>, CallbackFailure> {
    path.to_str().map(|path| path.encode_utf16().collect())
        .ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::InvalidInput, "GameManagerSettings path is not Android Unicode")))
}

pub(super) fn permissions_failure(error: native_file_utils::Failure) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}

fn xml_failure(error: io::Error) -> CallbackFailure {
    match native_xml::into_uncaught(error) {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}

pub(super) fn atomic_failure(error: io::Error) -> CallbackFailure {
    match native_framework::native_atomic_file::into_uncaught(error) {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}

fn serializer_failure(error: Box<dyn std::error::Error + Send + Sync>) -> CallbackFailure {
    match error.downcast::<CallbackFailure>() {
        Ok(error) => *error,
        Err(error) => match error.downcast::<io::Error>() {
            Ok(error) => match native_xml::into_uncaught(*error) {
                Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
                Err(error) => atomic_failure(error),
            },
            Err(error) => CallbackFailure::from_boxed(error),
        },
    }
}

fn is_xml_or_io_failure(failure: &CallbackFailure) -> bool {
    use native_framework::native_throwable_sdk::{has_catch_membership, CatchMembership};
    has_catch_membership(failure, CatchMembership::XmlPullParser)
        || has_catch_membership(failure, CatchMembership::IOException)
}

fn malformed(message: &str) -> Result<(), CallbackFailure> {
    native_log_wtf::wtf_message(SYSTEM, TAG, message)
        .map(|_| ()).map_err(native_log_wtf::LogPrintFailure::into_callback_failure)
}

fn report_file_failure(message: &str, failure: CallbackFailure) -> Result<(), CallbackFailure> {
    let cause = native_framework::native_throwable_sdk::retained_cause(&failure)
        .ok_or_else(|| failure.clone())?;
    unsafe { native_log_wtf::wtf_exception(SYSTEM, TAG, message, cause) }
        .map(|_| ()).map_err(native_log_wtf::LogPrintFailure::into_callback_failure)
}
