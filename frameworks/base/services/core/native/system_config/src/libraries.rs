// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/SystemConfig.java
// Copyright (C) 2022 The Android Open Source Project

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use xml::attribute::OwnedAttribute;
use xml::reader::{EventReader, XmlEvent};

/// Built-in Java/native library declared by Android `SystemConfig`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BuiltInLibrary {
    name: String,
    file: PathBuf,
    dependencies: Vec<String>,
    on_bootclasspath_since: Option<String>,
    on_bootclasspath_before: Option<String>,
    safely_ignored: bool,
    native: bool,
}

impl BuiltInLibrary {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    pub fn dependencies(&self) -> &[String] {
        &self.dependencies
    }

    pub fn on_bootclasspath_before(&self) -> Option<&str> {
        self.on_bootclasspath_before.as_deref()
    }

    pub fn on_bootclasspath_since(&self) -> Option<&str> {
        self.on_bootclasspath_since.as_deref()
    }

    pub fn is_safely_ignored(&self) -> bool {
        self.safely_ignored
    }

    pub fn is_native(&self) -> bool {
        self.native
    }
}

/// Ordered built-in library authority reconstructed from partition and APEX configuration.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SharedLibraryConfig {
    libraries: BTreeMap<String, BuiltInLibrary>,
    order: Vec<String>,
    current_sdk: i32,
    android_test_base_updater: bool,
}

impl SharedLibraryConfig {
    pub fn new(current_sdk: i32) -> Self {
        Self {
            current_sdk,
            // Android 14 AOSP removes android.test.base from the boot class path.
            android_test_base_updater: true,
            ..Self::default()
        }
    }

    pub fn set_android_test_base_updater(&mut self, enabled: bool) {
        self.android_test_base_updater = enabled;
    }

    pub fn android_test_base_updater(&self) -> bool {
        self.android_test_base_updater
    }

    pub fn current_sdk(&self) -> i32 {
        self.current_sdk
    }

    /// Parses one library-only XML document.
    pub fn parse_file_with_exists<F>(
        &mut self,
        reader: impl Read,
        mut file_exists: F,
    ) -> Result<(), SharedLibraryConfigError>
    where
        F: FnMut(&Path) -> bool,
    {
        let mut depth = 0_usize;
        let mut saw_root = false;
        for event in EventReader::new(reader) {
            match event.map_err(SharedLibraryConfigError::Xml)? {
                XmlEvent::StartElement {
                    name, attributes, ..
                } => {
                    depth += 1;
                    if depth == 1 {
                        if saw_root
                            || (name.local_name != "permissions" && name.local_name != "config")
                        {
                            return Err(SharedLibraryConfigError::UnexpectedRoot(name.local_name));
                        }
                        saw_root = true;
                    } else if depth == 2 {
                        self.parse_element(&name.local_name, &attributes, &mut file_exists);
                    }
                }
                XmlEvent::EndElement { .. } => {
                    depth = depth
                        .checked_sub(1)
                        .ok_or(SharedLibraryConfigError::DepthUnderflow)?;
                }
                _ => {}
            }
        }
        if !saw_root {
            return Err(SharedLibraryConfigError::MissingRoot);
        }
        Ok(())
    }

    pub(crate) fn parse_element<F>(
        &mut self,
        element: &str,
        attributes: &[OwnedAttribute],
        file_exists: &mut F,
    ) where
        F: FnMut(&Path) -> bool,
    {
        if element != "library" && element != "apex-library" {
            return;
        }
        let (Some(name), Some(file)) = (
            attribute(attributes, "name"),
            attribute(attributes, "file"),
        ) else {
            return;
        };
        if !sdk_at_least(self.current_sdk, attribute(attributes, "min-device-sdk"))
            || !sdk_at_most(self.current_sdk, attribute(attributes, "max-device-sdk"))
            || !file_exists(Path::new(file))
        {
            return;
        }
        let on_bootclasspath_since =
            attribute(attributes, "on-bootclasspath-since").map(str::to_owned);
        let on_bootclasspath_before =
            attribute(attributes, "on-bootclasspath-before").map(str::to_owned);
        let safely_ignored = on_bootclasspath_since
            .as_deref()
            .map(|version| sdk_at_least(self.current_sdk, Some(version)))
            .unwrap_or(false)
            || on_bootclasspath_before
                .as_deref()
                .map(|version| !sdk_at_least(self.current_sdk, Some(version)))
                .unwrap_or(false);
        self.insert(BuiltInLibrary {
            name: name.to_owned(),
            file: PathBuf::from(file),
            dependencies: attribute(attributes, "dependency")
                .map(java_colon_split)
                .unwrap_or_default(),
            on_bootclasspath_since,
            on_bootclasspath_before,
            safely_ignored,
            native: false,
        });
    }

    /// Parses one public native-library list with Android's literal single-space splitting.
    pub fn parse_public_native_libraries(&mut self, reader: impl Read) -> Result<(), io::Error> {
        for line in BufReader::new(reader).lines() {
            let line = line?;
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let trimmed = line.trim();
            let soname = trimmed.split(' ').next().unwrap_or("");
            self.insert(BuiltInLibrary {
                name: soname.to_owned(),
                file: PathBuf::from(soname),
                dependencies: Vec::new(),
                on_bootclasspath_since: None,
                on_bootclasspath_before: None,
                safely_ignored: false,
                native: true,
            });
        }
        Ok(())
    }

    pub fn library(&self, name: &str) -> Option<&BuiltInLibrary> {
        self.libraries.get(name)
    }

    /// Entries in Android ArrayMap insertion order; replacement retains the original position.
    pub fn libraries(&self) -> impl Iterator<Item = &BuiltInLibrary> {
        self.order
            .iter()
            .filter_map(|name| self.libraries.get(name))
    }

    pub fn len(&self) -> usize {
        self.libraries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.libraries.is_empty()
    }

    fn insert(&mut self, library: BuiltInLibrary) {
        if !self.libraries.contains_key(&library.name) {
            self.order.push(library.name.clone());
        }
        self.libraries.insert(library.name.clone(), library);
    }
}

/// One non-fatal configuration-file failure.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SharedLibraryConfigWarning {
    path: PathBuf,
    message: String,
}

impl SharedLibraryConfigWarning {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

/// Shared-library projection of the shared SystemConfig snapshot.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SharedLibraryConfigLoad {
    pub config: SharedLibraryConfig,
    pub warnings: Vec<SharedLibraryConfigWarning>,
}

impl SharedLibraryConfigLoad {
    /// Reads explicit XML directories and public native-library lists.
    pub fn read(
        current_sdk: i32,
        xml_directories: &[impl AsRef<Path>],
        native_library_lists: &[impl AsRef<Path>],
    ) -> Result<Self, io::Error> {
        let mut load = Self {
            config: SharedLibraryConfig::new(current_sdk),
            warnings: Vec::new(),
        };
        for directory in xml_directories {
            for path in super::configuration_files(directory.as_ref())? {
                match fs::File::open(&path)
                    .map_err(ConfigFileError::Io)
                    .and_then(|file| {
                        load.config
                            .parse_file_with_exists(file, Path::exists)
                            .map_err(ConfigFileError::Parse)
                    }) {
                    Ok(()) => {}
                    Err(error) => load.warnings.push(SharedLibraryConfigWarning {
                        path,
                        message: error.to_string(),
                    }),
                }
            }
        }
        for path in native_library_lists {
            let path = path.as_ref();
            match fs::File::open(path)
                .and_then(|file| load.config.parse_public_native_libraries(file))
            {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => load.warnings.push(SharedLibraryConfigWarning {
                    path: path.to_owned(),
                    message: error.to_string(),
                }),
            }
        }
        Ok(load)
    }

    /// Returns the library projection of the one process-shared Android SystemConfig instance.
    #[cfg(target_os = "android")]
    pub fn read_android_device() -> Result<Self, SharedLibraryDeviceLoadError> {
        let config =
            super::android_system_config().map_err(SharedLibraryDeviceLoadError::SystemConfig)?;
        Ok(Self {
            config: config.shared_libraries().clone(),
            warnings: config
                .warnings()
                .iter()
                .map(|warning| SharedLibraryConfigWarning {
                    path: warning.path().to_owned(),
                    message: warning.message().to_owned(),
                })
                .collect(),
        })
    }
}

#[derive(Debug)]
pub enum SharedLibraryDeviceLoadError {
    SystemConfig(super::SystemConfigLoadError),
}

impl fmt::Display for SharedLibraryDeviceLoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SystemConfig(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for SharedLibraryDeviceLoadError {}

/// Malformed library-only configuration XML.
#[derive(Debug)]
pub enum SharedLibraryConfigError {
    Xml(xml::reader::Error),
    MissingRoot,
    UnexpectedRoot(String),
    DepthUnderflow,
}

impl fmt::Display for SharedLibraryConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Xml(error) => write!(formatter, "shared-library config XML: {error}"),
            Self::MissingRoot => formatter.write_str("shared-library config has no root"),
            Self::UnexpectedRoot(root) => write!(
                formatter,
                "shared-library config has unexpected root {root:?}"
            ),
            Self::DepthUnderflow => formatter.write_str("shared-library config depth underflow"),
        }
    }
}

impl std::error::Error for SharedLibraryConfigError {}

#[derive(Debug)]
enum ConfigFileError {
    Io(io::Error),
    Parse(SharedLibraryConfigError),
}

impl fmt::Display for ConfigFileError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(formatter),
            Self::Parse(error) => error.fmt(formatter),
        }
    }
}

fn attribute<'a>(attributes: &'a [OwnedAttribute], name: &str) -> Option<&'a str> {
    attributes
        .iter()
        .find(|attribute| attribute.name.local_name == name)
        .map(|attribute| attribute.value.as_str())
}

pub(crate) fn sdk_at_least(current_sdk: i32, requirement: Option<&str>) -> bool {
    requirement.map_or(true, |requirement| {
        requirement
            .parse::<i32>()
            .map(|minimum| current_sdk >= minimum)
            .unwrap_or(false)
    })
}

fn sdk_at_most(current_sdk: i32, requirement: Option<&str>) -> bool {
    requirement.map_or(true, |requirement| {
        requirement
            .parse::<i32>()
            .map(|maximum| current_sdk <= maximum)
            .unwrap_or(true)
    })
}

fn java_colon_split(value: &str) -> Vec<String> {
    if value.is_empty() {
        return vec![String::new()];
    }
    let mut values = value.split(':').map(str::to_owned).collect::<Vec<_>>();
    while values.last().map(String::is_empty).unwrap_or(false) {
        values.pop();
    }
    values
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sdk_file_dependency_and_public_list_rules() {
        let mut config = SharedLibraryConfig::new(34);
        config
            .parse_file_with_exists(
                br#"<permissions>
                    <library name="base" file="/system/base.jar"/>
                    <apex-library name="dependent" file="/apex/dependent.jar"
                        dependency="base:missing" min-device-sdk="33"/>
                    <library name="future" file="/system/future.jar" min-device-sdk="35"/>
                    <library name="boot" file="/system/boot.jar"
                        on-bootclasspath-since="34"/>
                    <library name="absent" file="/system/absent.jar"/>
                </permissions>"#
                    .as_slice(),
                |path| path != Path::new("/system/absent.jar"),
            )
            .unwrap();
        config
            .parse_public_native_libraries(
                b"# comment\nlibpublic.so 64\nlibtab.so\t64\n".as_slice(),
            )
            .unwrap();
        assert_eq!(
            config.library("dependent").unwrap().dependencies(),
            ["base", "missing"]
        );
        assert!(config.library("boot").unwrap().is_safely_ignored());
        assert!(config.library("libpublic.so").unwrap().is_native());
        assert!(config.library("libtab.so\t64").is_some());
        assert!(config.library("future").is_none());
        assert!(config.library("absent").is_none());

        let mut trailing = SharedLibraryConfig::new(34);
        trailing
            .parse_file_with_exists(
                b"<permissions><library name=\"trailing\" file=\"/t\" dependency=\"a::\"/></permissions>".as_slice(),
                |_| true,
            )
            .unwrap();
        assert_eq!(trailing.library("trailing").unwrap().dependencies(), ["a"]);
    }

    #[test]
    fn replacement_keeps_array_map_position() {
        let mut config = SharedLibraryConfig::new(34);
        config
            .parse_file_with_exists(
                b"<permissions><library name=\"a\" file=\"/one\"/><library name=\"b\" file=\"/b\"/></permissions>".as_slice(),
                |_| true,
            )
            .unwrap();
        config
            .parse_file_with_exists(
                b"<permissions><library name=\"a\" file=\"/two\"/></permissions>".as_slice(),
                |_| true,
            )
            .unwrap();
        assert_eq!(
            config
                .libraries()
                .map(BuiltInLibrary::name)
                .collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert_eq!(config.library("a").unwrap().file(), Path::new("/two"));
    }
}
