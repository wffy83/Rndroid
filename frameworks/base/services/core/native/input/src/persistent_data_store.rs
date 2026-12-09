// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! InputManagerService's one PersistentDataStore. InputReader's touch calibration query is
//! the first reached read; writing stays at the later Binder/keyboard mutation entrances.

#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::TAG;
use native_framework::native_atomic_file::{self as atomic, AtomicFile};
use native_file_path_client::FilePath;
use native_framework::native_xml::{Element, Event, ResolvedReader, serializer::ResolvedSerializer};
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::Path;

const FILE: &str = "/data/system/input-manager-state.xml";
const IDENTITY: [f32; 6] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
const CALIBRATION_NAMES: [&str; 6] = [
    "x_scale", "x_ymix", "x_offset", "y_xmix", "y_scale", "y_offset",
];

#[allow(dead_code)] // Original fields are also consumed by later keyboard/Binder methods.
pub(super) struct PersistentDataStore {
    // Constructed in the Java field-initializer slot, before static port associations.
    file: AtomicFile,
    loaded: bool,
    dirty: bool,
    input_devices: HashMap<String, InputDeviceState>,
    key_remapping: HashMap<i32, i32>,
}

#[derive(Default)]
#[allow(dead_code)]
struct InputDeviceState {
    calibration: [Option<[f32; 6]>; 4],
    current_keyboard_layout: Option<String>,
    keyboard_layouts: Vec<String>,
    keyed_layouts: HashMap<String, String>,
    selected_layouts: Option<HashSet<String>>,
    backlight_brightness: HashMap<i32, i32>,
}

enum LoadFailure {
    // IOException/XmlPullParserException: load logs and clears the partially restored state.
    Caught(io::Error),
    // Float.parseFloat throws unchecked NumberFormatException: loadIfNeeded remains unmarked.
    Unchecked(String),
}
impl From<io::Error> for LoadFailure {
    fn from(value: io::Error) -> Self { Self::Caught(value) }
}
type ParseResult<T> = Result<T, LoadFailure>;

impl PersistentDataStore {
    pub(super) fn new() -> Result<Self, String> {
        let path = FilePath::new(Some(&FILE.to_utf16_vec()))
            .map_err(|error| error.to_string())?;
        let file = AtomicFile::with_commit_tag(path, "input-state".to_owned())
            .map_err(|error| error.to_string())?;
        Ok(Self { file, loaded: false, dirty: false,
            input_devices: HashMap::new(), key_remapping: HashMap::new() })
    }

    /// Caller holds InputManagerService.mDataStore's single monitor. The original getter first
    /// loads the entire file and clears every map on caught corruption, even for one descriptor.
    pub(super) fn get_touch_calibration(&mut self, descriptor: &str, rotation: i32)
        -> Result<[f32; 6], String> {
        self.load_if_needed()?;
        let Some(state) = self.input_devices.get(descriptor) else { return Ok(IDENTITY); };
        let Some(index) = usize::try_from(rotation).ok().filter(|index| *index < 4) else {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                "Cannot get touch calibration.");
            return Ok(IDENTITY);
        };
        Ok(state.calibration[index].unwrap_or(IDENTITY))
    }

    /// Original KeyboardBacklightController.restoreBacklightBrightness read under mDataStore.
    /// Absent descriptor or light ID remains OptionalInt.empty; the first read loads the same
    /// AtomicFile, including its corruption recovery and unchecked parse failure boundary.
    pub(super) fn get_keyboard_backlight_brightness(&mut self, descriptor: &str, light_id: i32)
        -> Result<Option<i32>, String> {
        self.load_if_needed()?;
        Ok(self.input_devices.get(descriptor)
            .and_then(|state| state.backlight_brightness.get(&light_id).copied()))
    }

    /// KeyRemapper.getKeyRemapping copies the entire original PDS map while its monitor is held.
    pub(super) fn get_key_remapping(&mut self) -> Result<HashMap<i32, i32>, String> {
        self.load_if_needed()?;
        Ok(self.key_remapping.clone())
    }

    /// Original device/IME layout mapping, sharing the same lazy file load.
    pub(super) fn get_keyboard_layout(&mut self, descriptor: &str, key: &str)
        -> Result<Option<String>, String> {
        self.load_if_needed()?;
        Ok(self.input_devices.get(descriptor).and_then(|state| state.keyed_layouts.get(key)).cloned())
    }

    /// Original setSelectedKeyboardLayouts copies the set and dirties on change;
    /// absent and an explicitly selected empty set remain different states.
    pub(super) fn set_selected_keyboard_layouts(&mut self, descriptor: &str, selected: &HashSet<String>)
        -> Result<bool, String> {
        self.load_if_needed()?;
        let state = match self.input_devices.entry(descriptor.to_owned()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                self.dirty = true;
                entry.insert(InputDeviceState::default())
            },
        };
        if state.selected_layouts.as_ref() == Some(selected) { return Ok(false); }
        state.selected_layouts = Some(selected.clone());
        self.dirty = true;
        Ok(true)
    }

    /// Original legacy current-layout lookup; it does not populate a missing device.
    pub(super) fn get_current_keyboard_layout(&mut self, descriptor: &str)
        -> Result<Option<String>, String> {
        self.load_if_needed()?;
        Ok(self.input_devices.get(descriptor).and_then(|state| state.current_keyboard_layout.clone()))
    }

    pub(super) fn set_current_keyboard_layout(&mut self, descriptor: &str, layout: &str)
        -> Result<bool, String> {
        self.load_if_needed()?;
        let state = match self.input_devices.entry(descriptor.to_owned()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                self.dirty = true;
                entry.insert(InputDeviceState::default())
            },
        };
        if state.current_keyboard_layout.as_deref() == Some(layout) { return Ok(false); }
        // Original Collections.binarySearch uses String's UTF-16 ordering.
        if let Err(index) = state.keyboard_layouts.binary_search_by(|entry|
            entry.encode_utf16().cmp(layout.encode_utf16())) {
            state.keyboard_layouts.insert(index, layout.to_owned());
        }
        state.current_keyboard_layout = Some(layout.to_owned());
        self.dirty = true;
        Ok(true)
    }

    /// KeyboardLayoutManager.updateKeyboardLayouts' one PDS-monitor mutation. Java deliberately
    /// does not call loadIfNeeded here: the Reader normally loaded this file earlier, and an
    /// untouched store must remain untouched until a later getter asks to load it.
    #[allow(dead_code)] // The KeyboardLayoutManager visitor is connected with its PM/XML batch.
    pub(super) fn remove_uninstalled_keyboard_layouts(&mut self, available: &HashSet<String>) {
        let mut changed = false;
        for state in self.input_devices.values_mut() {
            changed |= state.remove_uninstalled_keyboard_layouts(available);
        }
        if changed { self.dirty = true; }
    }

    /// Java's `finally { saveIfNeeded(); }` under that same PDS monitor. Caught IO is logged and
    /// still clears dirty; an unchecked serializer failure leaves dirty set and propagates.
    #[allow(dead_code)] // The KeyboardLayoutManager visitor is connected with its PM/XML batch.
    pub(super) fn save_if_needed(&mut self) -> Result<(), String> {
        if !self.dirty { return Ok(()); }
        self.save()?;
        self.dirty = false;
        Ok(())
    }

    fn save(&self) -> Result<(), String> {
        let path = Path::new(FILE);
        let (mut output, _) = match atomic::start_atomic_write(path) {
            Ok(output) => output,
            Err(error) => {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                    &format!("Failed to save input manager persistent store data.: {error}"));
                return Ok(());
            }
        };
        let serialized: Result<(), Box<dyn std::error::Error + Send + Sync>> = (|| {
            let mut xml = ResolvedSerializer::new(&mut output)?;
            self.save_to_xml(&mut xml)?;
            Ok(())
        })();
        match serialized {
            Ok(()) => match atomic::finish_atomic_write(path, &output) {
                Ok(()) => Ok(()),
                Err(error) => {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                        &format!("Failed to save input manager persistent store data.: {error}"));
                    Ok(())
                }
            },
            Err(error) => {
                let caught_io = native_framework::native_xml::serializer::is_io_error(error.as_ref());
                if let Err(rollback) = atomic::fail_atomic_write(path, &output) {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                        &format!("Failed to fail input manager persistent store write: {rollback}"));
                }
                if caught_io {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                        &format!("Failed to save input manager persistent store data.: {error}"));
                    Ok(())
                } else { Err(format!("Input persistent store unchecked serialization: {error}")) }
            }
        }
    }

    fn save_to_xml(&self, xml: &mut ResolvedSerializer<'_>)
        -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        xml.start_document()?;
        xml.start_tag("input-manager-state")?;
        xml.start_tag("key-remapping")?;
        for (from, to) in &self.key_remapping {
            xml.start_tag("remap")?;
            xml.attribute_int("from-key", *from)?;
            xml.attribute_int("to-key", *to)?;
            xml.end_tag("remap")?;
        }
        xml.end_tag("key-remapping")?;
        xml.start_tag("input-devices")?;
        for (descriptor, state) in &self.input_devices {
            xml.start_tag("input-device")?;
            xml.attribute("descriptor", descriptor)?;
            state.save_to_xml(xml)?;
            xml.end_tag("input-device")?;
        }
        xml.end_tag("input-devices")?;
        xml.end_tag("input-manager-state")?;
        xml.end_document()?;
        Ok(())
    }

    fn load_if_needed(&mut self) -> Result<(), String> {
        if !self.loaded {
            self.load()?;
            self.loaded = true;
        }
        Ok(())
    }

    fn clear_state(&mut self) {
        self.key_remapping.clear();
        self.input_devices.clear();
    }

    fn load(&mut self) -> Result<(), String> {
        self.clear_state();
        // AtomicFile.openRead performs legacy .bak restoration and stale .new cleanup before
        // opening. Only FileNotFoundException from this step is swallowed by the Java owner.
        let input = match atomic::open_atomic_read(Path::new(FILE)) {
            Ok(input) => input,
            Err(error) if atomic::is_file_not_found(&error) => return Ok(()),
            Err(error) => return Err(format!("Input AtomicFile.openRead: {error}")),
        };
        let parsed = ResolvedReader::from_input_stream(input)
            .map_err(LoadFailure::Caught)
            .and_then(|mut parser| self.load_from_xml(&mut parser));
        match parsed {
            Ok(()) => Ok(()),
            Err(LoadFailure::Caught(error)) if catches_load_error(&error) => {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                    &format!("Failed to load input manager persistent store data.: {error}"));
                self.clear_state();
                Ok(())
            }
            Err(LoadFailure::Caught(error)) => Err(format!("Input persistent store unchecked read: {error}")),
            Err(LoadFailure::Unchecked(error)) => Err(error),
        }
        // Dropping parser/input is Java's finally closeQuietly; no file handle is retained.
    }

    fn load_from_xml(&mut self, parser: &mut ResolvedReader) -> ParseResult<()> {
        let root = begin_document(parser, "input-manager-state")?;
        while let Some(child) = next_child(parser, root.depth)? {
            match child.name.as_str() {
                "key-remapping" => self.load_key_remapping(parser, child.depth)?,
                "input-devices" => self.load_input_devices(parser, child.depth)?,
                _ => {},
            }
        }
        Ok(())
    }

    fn load_key_remapping(&mut self, parser: &mut ResolvedReader, depth: usize)
        -> ParseResult<()> {
        while let Some(child) = next_child(parser, depth)? {
            if child.name == "remap" {
                let from = required_int(&child, "from-key")?;
                let to = required_int(&child, "to-key")?;
                self.key_remapping.insert(from, to);
            }
        }
        Ok(())
    }

    fn load_input_devices(&mut self, parser: &mut ResolvedReader, depth: usize)
        -> ParseResult<()> {
        while let Some(child) = next_child(parser, depth)? {
            if child.name != "input-device" { continue; }
            let descriptor = required_string(&child, "descriptor", "input-device")?;
            if self.input_devices.contains_key(&descriptor) {
                return Err(parse_error("Found duplicate input device."));
            }
            let state = InputDeviceState::load_from_xml(parser, child.depth)?;
            self.input_devices.insert(descriptor, state);
        }
        Ok(())
    }
}

impl InputDeviceState {
    fn remove_uninstalled_keyboard_layouts(&mut self, available: &HashSet<String>) -> bool {
        let mut changed = false;
        // Original reverse removal matters when the current layout is removed: its old index
        // selects the next entry, wrapping only if it was the final entry.
        for index in (0..self.keyboard_layouts.len()).rev() {
            if available.contains(&self.keyboard_layouts[index]) { continue; }
            let removed = self.keyboard_layouts.remove(index);
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, TAG,
                &format!("Removing uninstalled keyboard layout {removed}"));
            if self.current_keyboard_layout.as_deref() == Some(removed.as_str()) {
                self.current_keyboard_layout = if self.keyboard_layouts.is_empty() { None } else {
                    Some(self.keyboard_layouts[if index == self.keyboard_layouts.len() { 0 } else { index }].clone())
                };
            }
            changed = true;
        }
        let keyed_before = self.keyed_layouts.len();
        self.keyed_layouts.retain(|_, layout| available.contains(layout));
        changed || self.keyed_layouts.len() != keyed_before
    }

    fn save_to_xml(&self, xml: &mut ResolvedSerializer<'_>)
        -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        for layout in &self.keyboard_layouts {
            xml.start_tag("keyboard-layout")?;
            xml.attribute("descriptor", layout)?;
            if self.current_keyboard_layout.as_ref() == Some(layout) {
                xml.attribute_boolean("current", true)?;
            }
            xml.end_tag("keyboard-layout")?;
        }
        for (key, layout) in &self.keyed_layouts {
            xml.start_tag("keyed-keyboard-layout")?;
            xml.attribute("key", key)?;
            xml.attribute("layout", layout)?;
            xml.end_tag("keyed-keyboard-layout")?;
        }
        if let Some(layouts) = &self.selected_layouts {
            for layout in layouts {
                xml.start_tag("selected-keyboard-layout")?;
                xml.attribute("layout", layout)?;
                xml.end_tag("selected-keyboard-layout")?;
            }
        }
        for (light, brightness) in &self.backlight_brightness {
            xml.start_tag("light-info")?;
            xml.attribute_int("light-id", *light)?;
            xml.attribute_int("light-brightness", *brightness)?;
            xml.end_tag("light-info")?;
        }
        for (rotation, calibration) in self.calibration.iter().enumerate() {
            let Some(matrix) = calibration else { continue; };
            xml.start_tag("calibration")?;
            xml.attribute("format", "affine")?;
            xml.attribute("rotation", ["0", "90", "180", "270"][rotation])?;
            for (name, value) in CALIBRATION_NAMES.iter().zip(matrix.iter()) {
                xml.start_tag(name)?;
                xml.text(&native_float_client::to_string(*value))?;
                xml.end_tag(name)?;
            }
            xml.end_tag("calibration")?;
        }
        Ok(())
    }

    fn load_from_xml(parser: &mut ResolvedReader, depth: usize) -> ParseResult<Self> {
        let mut state = Self::default();
        while let Some(child) = next_child(parser, depth)? {
            match child.name.as_str() {
                "keyboard-layout" => {
                    let descriptor = required_string(&child, "descriptor", "keyboard-layout")?;
                    if state.keyboard_layouts.contains(&descriptor) {
                        return Err(parse_error("Found duplicate keyboard layout."));
                    }
                    state.keyboard_layouts.push(descriptor.clone());
                    if child.string("current").as_deref() == Some("true") {
                        if state.current_keyboard_layout.is_some() {
                            return Err(parse_error("Found multiple current keyboard layouts."));
                        }
                        state.current_keyboard_layout = Some(descriptor);
                    }
                }
                "keyed-keyboard-layout" => {
                    let key = required_string(&child, "key", "keyed-keyboard-layout")?;
                    let layout = required_string(&child, "layout", "keyed-keyboard-layout")?;
                    state.keyed_layouts.insert(key, layout);
                }
                "selected-keyboard-layout" => {
                    let layout = required_string(&child, "layout", "selected-keyboard-layout")?;
                    state.selected_layouts.get_or_insert_with(HashSet::new).insert(layout);
                }
                "light-info" => {
                    let light = required_int(&child, "light-id")?;
                    let brightness = required_int(&child, "light-brightness")?;
                    state.backlight_brightness.insert(light, brightness);
                }
                "calibration" => state.load_calibration(parser, &child)?,
                _ => {},
            }
        }
        state.keyboard_layouts.sort();
        if state.current_keyboard_layout.is_none() {
            state.current_keyboard_layout = state.keyboard_layouts.first().cloned();
        }
        Ok(state)
    }

    fn load_calibration(&mut self, parser: &mut ResolvedReader, element: &Element)
        -> ParseResult<()> {
        let format = required_string(element, "format", "calibration")?;
        if format != "affine" { return Err(parse_error("Unsupported format for calibration.")); }
        let rotation = match element.string("rotation") {
            None => None,
            Some(value) => Some(match value.as_str() {
                "0" => 0, "90" => 1, "180" => 2, "270" => 3,
                _ => return Err(parse_error("Unsupported rotation for calibration.")),
            }),
        };
        let mut matrix = IDENTITY;
        while let Some(child) = next_child(parser, element.depth)? {
            let tag = child.name.to_lowercase();
            let value = next_text(parser, child.depth)?;
            if let Some(index) = CALIBRATION_NAMES.iter().position(|name| *name == tag) {
                matrix[index] = native_float_client::parse(&value)
                    .map_err(|error| LoadFailure::Unchecked(format!("NumberFormatException: {error}")))?;
            }
        }
        match rotation {
            Some(index) => self.calibration[index] = Some(matrix),
            None => self.calibration.fill(Some(matrix)),
        }
        Ok(())
    }
}

fn begin_document(parser: &mut ResolvedReader, expected: &str) -> ParseResult<Element> {
    loop {
        match parser.next_event()? {
            Event::Start(root) if root.name == expected => return Ok(root),
            Event::Start(root) => return Err(parse_error(format!(
                "Unexpected start tag: found {}, expected {expected}", root.name))),
            Event::EndDocument => return Err(parse_error("No start tag found")),
            _ => {},
        }
    }
}

// XmlUtils.nextElementWithin accepts only direct children and stops on the matching end tag.
fn next_child(parser: &mut ResolvedReader, outer: usize) -> ParseResult<Option<Element>> {
    loop {
        match parser.next_event()? {
            Event::Start(element) if element.depth == outer + 1 => return Ok(Some(element)),
            Event::End { depth, .. } if depth == outer => return Ok(None),
            Event::EndDocument => return Ok(None),
            _ => {},
        }
    }
}

fn next_text(parser: &mut ResolvedReader, outer: usize) -> ParseResult<String> {
    let mut result = String::new();
    loop {
        match parser.next_event()? {
            Event::Text(value) => result.push_str(&value),
            Event::End { depth, .. } if depth == outer => return Ok(result),
            Event::Start(_) => return Err(parse_error("Unexpected nested element in calibration value")),
            Event::EndDocument => return Err(parse_error("Unexpected end of calibration value")),
            _ => {},
        }
    }
}

fn required_string(element: &Element, name: &str, tag: &str) -> ParseResult<String> {
    element.string(name).ok_or_else(|| parse_error(format!(
        "Missing {name} attribute on {tag}.")))
}

fn required_int(element: &Element, name: &str) -> ParseResult<i32> {
    element.attributes.iter().find(|attribute| attribute.name == name)
        .and_then(|attribute| attribute.value.as_i32())
        .ok_or_else(|| parse_error(format!("Invalid or missing {name} attribute")))
}

fn parse_error(message: impl Into<String>) -> LoadFailure {
    LoadFailure::Caught(io::Error::new(io::ErrorKind::InvalidData, message.into()))
}

fn catches_load_error(error: &io::Error) -> bool {
    error.kind() != io::ErrorKind::OutOfMemory
        && native_framework::native_xml::is_sniff_io_error(error)
            .unwrap_or_else(|| atomic::is_io_error(error))
}
