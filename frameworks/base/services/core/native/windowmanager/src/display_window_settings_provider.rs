// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/DisplayWindowSettingsProvider.java
// Copyright (C) 2020 The Android Open Source Project

//! Android 14 DisplayWindowSettingsProvider: the WMS-owned base/override XML authority.
//!
//! Construction is inside WindowManagerService.main, after its class initializer and before
//! DisplayThread.runWithScissors. The two AtomicFiles are read in original base-then-override
//! order. No SystemServer mirror of these maps or files is created.

use native_framework::native_atomic_file::{fail_atomic_write, finish_atomic_write, open_atomic_read,
    start_atomic_write};
use native_framework::native_display_info::DisplayInfo;
use native_framework::native_environment_root::{data_platform_path, partition_platform_path, Partition};
use native_file_path_client::{FilePath, OperationError};
use native_framework::SystemConfigFileCommitEventLogger;
use native_framework::native_xml::serializer::{is_io_error as serializer_is_io_error, ResolvedSerializer};
use native_framework::native_xml::{Element, Event, ResolvedReader};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const TAG: &str = "WindowManager";
const COMMIT_TAG: &str = "wm-displays";
const BASE_FILE: &str = "etc/display_settings.xml";
const OVERRIDE_FILE: &str = "system/display_settings.xml";
const IDENTIFIER_PORT: i32 = 1;

fn info(message: &str) {
    native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM, TAG, message);
}
fn warn(message: &str) {
    native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, TAG, message);
}

/// The original nested DisplayWindowSettings.SettingsProvider.SettingsEntry values. `None`
/// retains nullable fields; zero means the AOSP undefined sentinel only for non-null fields.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::window_manager) struct SettingsEntry {
    /// Preferred windowing mode, or zero when unspecified.
    pub(in crate::window_manager) windowing_mode: i32,
    /// Nullable user-rotation mode.
    pub(in crate::window_manager) user_rotation_mode: Option<i32>,
    /// Nullable user rotation.
    pub(in crate::window_manager) user_rotation: Option<i32>,
    /// Forced logical width, or zero when unspecified.
    pub(in crate::window_manager) forced_width: i32,
    /// Forced logical height, or zero when unspecified.
    pub(in crate::window_manager) forced_height: i32,
    /// Forced display density, or zero when unspecified.
    pub(in crate::window_manager) forced_density: i32,
    /// Nullable scaling mode.
    pub(in crate::window_manager) forced_scaling_mode: Option<i32>,
    /// Content removal behavior, or zero when unspecified.
    pub(in crate::window_manager) remove_content_mode: i32,
    /// Whether content may show over an insecure keyguard.
    pub(in crate::window_manager) should_show_with_insecure_keyguard: Option<bool>,
    /// Whether system decor is shown on this display.
    pub(in crate::window_manager) should_show_system_decors: Option<bool>,
    /// Nullable input-method policy.
    pub(in crate::window_manager) ime_policy: Option<i32>,
    /// Nullable fixed-to-user rotation mode.
    pub(in crate::window_manager) fixed_to_user_rotation: Option<i32>,
    /// Nullable orientation-request override.
    pub(in crate::window_manager) ignore_orientation_request: Option<bool>,
    /// Nullable display-cutout override.
    pub(in crate::window_manager) ignore_display_cutout: Option<bool>,
    /// Nullable move-to-top behavior.
    pub(in crate::window_manager) dont_move_to_top: Option<bool>,
}

impl SettingsEntry {
    /// AOSP's all-undefined check, including width and height independently.
    pub(in crate::window_manager) fn is_empty(&self) -> bool { *self == Self::default() }

    /// `setTo` copies every field, including undefined values, and reports changed-only writes.
    pub(in crate::window_manager) fn set_to(&mut self, other: &Self) -> bool {
        if self == other { return false; }
        *self = other.clone();
        true
    }

    /// `updateFrom` overlays only non-undefined base/override values, in AOSP field order.
    pub(in crate::window_manager) fn update_from(&mut self, delta: &Self) -> bool {
        let before = self.clone();
        if delta.windowing_mode != 0 { self.windowing_mode = delta.windowing_mode; }
        if let Some(value) = delta.user_rotation_mode { self.user_rotation_mode = Some(value); }
        if let Some(value) = delta.user_rotation { self.user_rotation = Some(value); }
        if delta.forced_width != 0 { self.forced_width = delta.forced_width; }
        if delta.forced_height != 0 { self.forced_height = delta.forced_height; }
        if delta.forced_density != 0 { self.forced_density = delta.forced_density; }
        if let Some(value) = delta.forced_scaling_mode { self.forced_scaling_mode = Some(value); }
        if delta.remove_content_mode != 0 { self.remove_content_mode = delta.remove_content_mode; }
        if let Some(value) = delta.should_show_with_insecure_keyguard {
            self.should_show_with_insecure_keyguard = Some(value);
        }
        if let Some(value) = delta.should_show_system_decors {
            self.should_show_system_decors = Some(value);
        }
        if let Some(value) = delta.ime_policy { self.ime_policy = Some(value); }
        if let Some(value) = delta.fixed_to_user_rotation {
            self.fixed_to_user_rotation = Some(value);
        }
        if let Some(value) = delta.ignore_orientation_request {
            self.ignore_orientation_request = Some(value);
        }
        if let Some(value) = delta.ignore_display_cutout { self.ignore_display_cutout = Some(value); }
        if let Some(value) = delta.dont_move_to_top { self.dont_move_to_top = Some(value); }
        *self != before
    }
}

// java.util.HashMap is the original storage container. Its bucket iteration is observable
// when the provider rewrites XML. Preserve String's UTF-16 hash and encounter order within
// each bucket; no process-random Rust HashMap iteration may reorder the serialized entries.
#[derive(Clone, Default)]
struct DisplayMap {
    capacity: usize,
    entries: Vec<(Option<String>, SettingsEntry)>,
}

impl DisplayMap {
    fn get(&self, key: &Option<String>) -> Option<&SettingsEntry> {
        self.entries.iter().find(|(name, _)| name == key).map(|(_, value)| value)
    }
    fn get_mut(&mut self, key: &Option<String>) -> Option<&mut SettingsEntry> {
        self.entries.iter_mut().find(|(name, _)| name == key).map(|(_, value)| value)
    }
    fn put(&mut self, key: Option<String>, value: SettingsEntry) {
        if let Some(existing) = self.get_mut(&key) { *existing = value; return; }
        if self.capacity == 0 { self.capacity = 16; }
        if self.entries.len() + 1 > self.capacity * 3 / 4 { self.capacity *= 2; }
        self.entries.push((key, value));
    }
    fn remove(&mut self, key: &Option<String>) -> Option<SettingsEntry> {
        let index = self.entries.iter().position(|(name, _)| name == key)?;
        Some(self.entries.remove(index).1)
    }
    fn put_all(&mut self, other: &Self) {
        let count = other.entries.len();
        if self.capacity == 0 && count != 0 {
            let target = (count as f32 / 0.75 + 1.0) as usize;
            self.capacity = target.next_power_of_two().max(1);
        }
        for (key, value) in other.ordered() { self.put(key.clone(), value.clone()); }
    }
    fn ordered(&self) -> Vec<&(Option<String>, SettingsEntry)> {
        let mut order: Vec<usize> = (0..self.entries.len()).collect();
        native_framework::native_arrays::sort_indices_by(&mut order, &mut |left, right| {
            self.bucket(&self.entries[left].0).cmp(&self.bucket(&self.entries[right].0))
        });
        order.into_iter().map(|index| &self.entries[index]).collect()
    }
    fn bucket(&self, key: &Option<String>) -> usize {
        let hash = key.as_ref().map_or(0, |value| value.encode_utf16()
            .fold(0u32, |hash, unit| hash.wrapping_mul(31).wrapping_add(u32::from(unit))));
        ((hash ^ (hash >> 16)) as usize) & (self.capacity.max(1) - 1)
    }
    fn clear(&mut self) { self.entries.clear(); }
}

#[derive(Default)]
struct FileData { identifier_type: i32, settings: DisplayMap }

struct AtomicFileStorage {
    path: PathBuf,
    commit_logger: SystemConfigFileCommitEventLogger,
}
impl AtomicFileStorage {
    fn new(path: PathBuf) -> Self {
        Self { path, commit_logger: SystemConfigFileCommitEventLogger::new(COMMIT_TAG.to_owned()) }
    }
}

struct ReadableSettings { identifier_type: i32, settings: DisplayMap }
impl ReadableSettings {
    fn new(storage: &AtomicFileStorage) -> io::Result<Self> {
        let mut state = Self { identifier_type: 0, settings: DisplayMap::default() };
        if let Some(data) = read_settings(storage)? {
            state.identifier_type = data.identifier_type;
            state.settings.put_all(&data.settings);
        }
        Ok(state)
    }
    fn identifier(&self, display: &DisplayInfo) -> Option<String> {
        if self.identifier_type == IDENTIFIER_PORT {
            if let Some(address) = display.physical_address {
                return Some(format!("port:{}", (address as u64) & 0xff));
            }
        }
        display.unique_id.clone()
    }
    fn get_entry(&mut self, display: &DisplayInfo) -> Option<&SettingsEntry> {
        let key = self.identifier(display);
        if self.settings.get(&key).is_none() {
            if let Some(legacy) = self.settings.remove(&display.name) {
                self.settings.put(key.clone(), legacy);
            }
        }
        self.settings.get(&key)
    }
}

struct WritableSettings {
    readable: ReadableSettings,
    storage: AtomicFileStorage,
}
impl WritableSettings {
    fn new(storage: AtomicFileStorage) -> io::Result<Self> {
        let readable = ReadableSettings::new(&storage)?;
        Ok(Self { readable, storage })
    }
    fn get_or_create_key(&mut self, display: &DisplayInfo) -> io::Result<Option<String>> {
        let key = self.readable.identifier(display);
        if self.readable.settings.get(&key).is_some() { return Ok(key); }
        if let Some(legacy) = self.readable.settings.remove(&display.name) {
            self.readable.settings.put(key.clone(), legacy);
            self.write_settings()?;
            return Ok(key);
        }
        self.readable.settings.put(key.clone(), SettingsEntry::default());
        Ok(key)
    }
    fn write_settings(&mut self) -> io::Result<()> {
        let mut data = FileData { identifier_type: self.readable.identifier_type,
            ..FileData::default() };
        data.settings.put_all(&self.readable.settings);
        self.storage.write_settings(&data)
    }
}

/// WMS's single provider, retaining independent base and override maps and the exact
/// AtomicFile-backed override writer. The product path is chosen once at construction.
pub(in crate::window_manager) struct DisplayWindowSettingsProvider {
    base: ReadableSettings,
    overrides: WritableSettings,
}
impl DisplayWindowSettingsProvider {
    /// Original default constructor, including product/vendor fallback before either read.
    pub(in crate::window_manager) fn construct() -> io::Result<Self> {
        let base_storage = AtomicFileStorage::new(vendor_settings_file()?);
        let override_storage = AtomicFileStorage::new(
            data_platform_path().map_err(other)?.join(OVERRIDE_FILE));
        let base = ReadableSettings::new(&base_storage)?;
        let overrides = WritableSettings::new(override_storage)?;
        Ok(Self { base, overrides })
    }

    /// Original replacement reloads the base file; a failed load leaves the old map assigned.
    pub(in crate::window_manager) fn set_base_settings_file_path(&mut self, path: Option<&str>) -> io::Result<()> {
        let existing = path.map(Path::new).map(file_exists).transpose()?.unwrap_or(false);
        let file = if existing { PathBuf::from(path.expect("existing path")) } else {
            warn(&format!("display settings {} does not exist, using vendor defaults",
                path.unwrap_or("null")));
            vendor_settings_file()?
        };
        let replacement = ReadableSettings::new(&AtomicFileStorage::new(file))?;
        self.base = replacement;
        Ok(())
    }

    /// Base settings overlaid with the persisted override, including legacy-name migration.
    pub(in crate::window_manager) fn get_settings(&mut self, display: &DisplayInfo) -> io::Result<SettingsEntry> {
        let base = self.base.get_entry(display).cloned();
        let key = self.overrides.get_or_create_key(display)?;
        let override_entry = self.overrides.readable.settings.get(&key)
            .expect("getOrCreateSettingsEntry retains entry");
        Ok(match base {
            None => override_entry.clone(),
            Some(mut entry) => { entry.update_from(override_entry); entry },
        })
    }

    /// Copy, not a mutable reference into the provider's override map.
    pub(in crate::window_manager) fn get_override_settings(&mut self, display: &DisplayInfo) -> io::Result<SettingsEntry> {
        let key = self.overrides.get_or_create_key(display)?;
        Ok(self.overrides.readable.settings.get(&key)
            .expect("getOrCreateSettingsEntry retains entry").clone())
    }

    /// `getOrCreate` may first persist a legacy-key migration; changed-only write follows.
    pub(in crate::window_manager) fn update_override_settings(&mut self, display: &DisplayInfo,
        settings: &SettingsEntry) -> io::Result<()> {
        let key = self.overrides.get_or_create_key(display)?;
        let changed = self.overrides.readable.settings.get_mut(&key)
            .expect("getOrCreateSettingsEntry retains entry").set_to(settings);
        if changed { self.overrides.write_settings()?; }
        Ok(())
    }
}

fn other(error: impl std::error::Error + Send + Sync + 'static) -> io::Error {
    io::Error::new(io::ErrorKind::Other, error)
}
fn file_exists(path: &Path) -> io::Result<bool> {
    let file = FilePath::from_native_path(path)?;
    file.exists().map_err(|error| OperationError::from(error).into_io())
}
fn vendor_settings_file() -> io::Result<PathBuf> {
    let product = partition_platform_path(Partition::Product).map_err(other)?.join(BASE_FILE);
    if file_exists(&product)? { return Ok(product); }
    Ok(partition_platform_path(Partition::Vendor).map_err(other)?.join(BASE_FILE))
}

fn read_settings(storage: &AtomicFileStorage) -> io::Result<Option<FileData>> {
    let input = match open_atomic_read(&storage.path) {
        Ok(input) => input,
        Err(error) if native_framework::native_atomic_file::is_io_error(&error) => {
            info("No existing display settings, starting empty");
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let mut data = FileData::default();
    let parsed = ResolvedReader::from_input_stream(input)
        .and_then(|mut reader| parse_settings(&mut reader, &mut data));
    if let Err(error) = parsed {
        // Java catches IllegalState/NullPointer/NumberFormat/parser/IO/IndexOutOfBounds,
        // but not an arbitrary StrictMode/security runtime failure or an Error. Keep the
        // pread NullPointer case distinct from the other policy runtime exceptions.
        let caught = if let Some(sniff_io) = native_framework::native_xml::is_sniff_io_error(&error) {
            sniff_io || native_framework::native_xml::is_sniff_null_pointer_exception(&error)
        } else {
            error.kind() != io::ErrorKind::OutOfMemory
                && native_framework::native_atomic_file::is_io_error(&error)
        };
        if !caught {
            return Err(error);
        }
        warn(&format!("Failed parsing {error}"));
        data.settings.clear(); // AOSP retains a config identifier parsed before the failure.
    }
    Ok(Some(data))
}

fn parse_settings(reader: &mut ResolvedReader, data: &mut FileData) -> io::Result<()> {
    let outer_depth = loop {
        match reader.next_event()? {
            Event::Start(element) => break element.depth,
            Event::EndDocument => return Err(io::Error::new(io::ErrorKind::InvalidData,
                "no start tag found")),
            Event::End { .. } | Event::Text(_) => {},
        }
    };
    loop {
        match reader.next_event()? {
            Event::Start(element) => match element.name.as_str() {
                "display" => read_display(reader, &element, data)?,
                "config" => {
                    data.identifier_type = element.integer("identifier", 0);
                    skip_current_tag(reader, element.depth)?;
                }
                _ => {
                    warn(&format!("Unknown element under <display-settings>: {}", element.name));
                    skip_current_tag(reader, element.depth)?;
                }
            },
            Event::End { depth, .. } if depth <= outer_depth => return Ok(()),
            Event::EndDocument => return Ok(()),
            Event::End { .. } | Event::Text(_) => {},
        }
    }
}

fn read_display(reader: &mut ResolvedReader, element: &Element,
    data: &mut FileData) -> io::Result<()> {
    if let Some(name) = element.string("name") {
        let entry = SettingsEntry {
            windowing_mode: element.integer("windowingMode", 0),
            user_rotation_mode: optional_int(element, "userRotationMode"),
            user_rotation: optional_int(element, "userRotation"),
            forced_width: element.integer("forcedWidth", 0),
            forced_height: element.integer("forcedHeight", 0),
            forced_density: element.integer("forcedDensity", 0),
            forced_scaling_mode: optional_int(element, "forcedScalingMode"),
            remove_content_mode: element.integer("removeContentMode", 0),
            should_show_with_insecure_keyguard:
                element.optional_boolean("shouldShowWithInsecureKeyguard"),
            should_show_system_decors: element.optional_boolean("shouldShowSystemDecors"),
            ime_policy: element.optional_boolean("shouldShowIme")
                .map(|show| if show { 0 } else { 1 })
                .or_else(|| optional_int(element, "imePolicy")),
            fixed_to_user_rotation: optional_int(element, "fixedToUserRotation"),
            ignore_orientation_request: element.optional_boolean("ignoreOrientationRequest"),
            ignore_display_cutout: element.optional_boolean("ignoreDisplayCutout"),
            dont_move_to_top: element.optional_boolean("dontMoveToTop"),
        };
        data.settings.put(Some(name), entry);
    }
    skip_current_tag(reader, element.depth)
}

fn optional_int(element: &Element, name: &str) -> Option<i32> {
    element.attributes.iter().find(|attribute| attribute.name == name)
        .and_then(|attribute| attribute.value.as_i32())
}

fn skip_current_tag(reader: &mut ResolvedReader, outer_depth: usize) -> io::Result<()> {
    loop {
        match reader.next_event()? {
            Event::End { depth, .. } if depth <= outer_depth => return Ok(()),
            Event::EndDocument => return Ok(()),
            _ => {},
        }
    }
}

impl AtomicFileStorage {
    fn write_settings(&mut self, data: &FileData) -> io::Result<()> {
        self.commit_logger.on_start_write();
        let (mut output, _) = match start_atomic_write(&self.path) {
            Ok(output) => output,
            Err(error) if native_framework::native_atomic_file::is_io_error(&error) => {
                warn(&format!("Failed to write display settings: {error}"));
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        let serialized = serialize_settings(&mut output, data);
        match serialized {
            Ok(()) => {
                finish_atomic_write(&self.path, &output)?;
                self.commit_logger.on_finish_write();
                Ok(())
            }
            Err(error) => {
                let is_io = serializer_is_io_error(error.as_ref());
                if is_io { warn(&format!("Failed to write display window settings. {error}")); }
                // AtomicFileStorage.finishWrite is called from finally even for unchecked
                // serializer failures; it must not retain a partially written .new file.
                fail_atomic_write(&self.path, &output)?;
                if is_io { Ok(()) } else { Err(io::Error::new(io::ErrorKind::Other, error)) }
            }
        }
    }
}

#[derive(Debug)]
struct NullDisplayIdentifier;
impl std::fmt::Display for NullDisplayIdentifier {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("null display identifier")
    }
}
impl std::error::Error for NullDisplayIdentifier {}

fn serialize_settings(output: &mut dyn Write, data: &FileData)
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut out = ResolvedSerializer::new(output)?;
    out.start_document()?;
    out.start_tag("display-settings")?;
    out.start_tag("config")?;
    out.attribute_int("identifier", data.identifier_type)?;
    out.end_tag("config")?;
    for (name, entry) in data.settings.ordered() {
        if entry.is_empty() { continue; }
        out.start_tag("display")?;
        out.attribute("name", name.as_deref().ok_or(NullDisplayIdentifier)?)?;
        if entry.windowing_mode != 0 { out.attribute_int("windowingMode", entry.windowing_mode)?; }
        if let Some(value) = entry.user_rotation_mode { out.attribute_int("userRotationMode", value)?; }
        if let Some(value) = entry.user_rotation { out.attribute_int("userRotation", value)?; }
        if entry.forced_width != 0 && entry.forced_height != 0 {
            out.attribute_int("forcedWidth", entry.forced_width)?;
            out.attribute_int("forcedHeight", entry.forced_height)?;
        }
        if entry.forced_density != 0 { out.attribute_int("forcedDensity", entry.forced_density)?; }
        if let Some(value) = entry.forced_scaling_mode {
            out.attribute_int("forcedScalingMode", value)?;
        }
        if entry.remove_content_mode != 0 {
            out.attribute_int("removeContentMode", entry.remove_content_mode)?;
        }
        if let Some(value) = entry.should_show_with_insecure_keyguard {
            out.attribute_boolean("shouldShowWithInsecureKeyguard", value)?;
        }
        if let Some(value) = entry.should_show_system_decors {
            out.attribute_boolean("shouldShowSystemDecors", value)?;
        }
        if let Some(value) = entry.ime_policy { out.attribute_int("imePolicy", value)?; }
        if let Some(value) = entry.fixed_to_user_rotation {
            out.attribute_int("fixedToUserRotation", value)?;
        }
        if let Some(value) = entry.ignore_orientation_request {
            out.attribute_boolean("ignoreOrientationRequest", value)?;
        }
        if let Some(value) = entry.ignore_display_cutout {
            out.attribute_boolean("ignoreDisplayCutout", value)?;
        }
        if let Some(value) = entry.dont_move_to_top {
            out.attribute_boolean("dontMoveToTop", value)?;
        }
        out.end_tag("display")?;
    }
    out.end_tag("display-settings")?;
    out.end_document()?;
    Ok(())
}
