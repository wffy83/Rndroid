// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DisplayManagerService's original PersistentDataStore. Restore mutates accepted state in
//! place under the caller's DMS SyncRoot; its separate file-access monitor excludes queued
//! writes. This is not a replacement Settings authority or a success/readiness cache.
#![allow(missing_docs)]
#[cfg(native_services_image)]
use native_framework::native_core_oj::native_decimal_parse;
#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::display_service::{display_device::DisplayDevice, display_device_config::Result};
use native_framework::native_atomic_file::{is_file_not_found, open_atomic_read};
use native_framework::native_background_thread::BackgroundThread;
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use native_monitor_client::Monitor;
use native_framework::native_xml::{Element, Event, ResolvedReader};
use std::{collections::HashMap, io::{self, Write}, path::Path, sync::{Arc, Mutex, MutexGuard}};
use native_framework::native_xml::serializer::ResolvedSerializer;
use native_framework::SystemConfigFileCommitEventLogger;

const TAG: &str = "DisplayManager.PersistentDataStore";
const FILE: &str = "/data/system/display-manager-state.xml";
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }

#[derive(Debug)]
struct Unfinished(&'static str);
impl std::fmt::Display for Unfinished {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "Unfinished Android path: {}", self.0) }
}
impl std::error::Error for Unfinished {}
fn xml_error(message: &str) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, message.to_owned()) }

#[derive(Clone)]
struct DisplayState {
    color: i32, brightness: f32, width: i32, height: i32, refresh_rate: f32,
}
impl Default for DisplayState {
    fn default() -> Self { Self { color: 0, brightness: f32::NAN, width: 0, height: 0, refresh_rate: 0.0 } }
}
#[derive(Clone)]
struct State {
    displays: HashMap<String, DisplayState>,
    stable_width: i32, stable_height: i32, brightness_nits: f32,
    loaded: bool, dirty: bool,
}
impl Default for State {
    fn default() -> Self { Self { displays: HashMap::new(), stable_width: 0, stable_height: 0,
        brightness_nits: -1.0, loaded: false, dirty: false } }
}
pub struct PersistentDataStore {
    state: Mutex<State>,
    file: Arc<FileAccess>,
    /// A distinct Handler on original android.bg, NOT BackgroundThread's shared Handler.
    /// save() will remove only this Handler's pending writes, never another owner's work.
    handler: TypedHandler<Vec<u8>>,
}
struct FileAccess { monitor: Monitor, logger: Mutex<SystemConfigFileCommitEventLogger> }
impl TypedEventDispatcher<Vec<u8>> for FileAccess {
    fn dispatch(&self, bytes: Vec<u8>) { if let Err(error) = self.try_dispatch(bytes) { panic!("{error}"); } }
    fn try_dispatch(&self, bytes: Vec<u8>) -> std::result::Result<(), CallbackFailure> {
        self.write(bytes).map_err(CallbackFailure::from_boxed)
    }
}
impl FileAccess {
    fn write(&self, bytes: Vec<u8>) -> Result<()> {
        let _guard = self.monitor.enter();
        lock(&self.logger).on_start_write();
        let (mut stream, _) = match native_framework::native_atomic_file::start_atomic_write(Path::new(FILE)) {
            Ok(stream) => stream,
            Err(error) if native_framework::native_atomic_file::is_io_error(&error) => {
                warn_save(&error); return Ok(());
            },
            Err(error) => return Err(error.into()),
        };
        let result = stream.write_all(&bytes).and_then(|_| stream.flush());
        let result = match result {
            Err(error) if native_framework::native_atomic_file::is_io_error(&error) => { warn_save(&error); Ok(()) },
            other => other,
        };
        // Original finally finishWrite(fileOutput, true), even after write/flush failure.
        // Do not silently repair AOSP with failWrite or retry. A finally failure supersedes
        // the prior failure; otherwise non-IOException propagates after the finish operation.
        native_framework::native_atomic_file::finish_atomic_write(Path::new(FILE), &stream)?;
        lock(&self.logger).on_finish_write();
        result.map_err(Into::into)
    }
}
fn warn_save(error: &dyn std::fmt::Display) {
    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
        &format!("Failed to save display manager persistent store data.: {error}"));
}
impl PersistentDataStore {
    /// Original per-display lookup, then global fallback, for the currently admitted empty maps.
    /// The XML reader rejects every nonempty BrightnessConfiguration, and no configuration setter
    /// exists yet. Thus absence follows from actual loaded data, not an assumed recovery default.
    pub fn require_absent_brightness_configuration(&self, _unique_id: &str, _serial: i32) -> Result<()> {
        self.load_if_needed()?;
        // Both original getters call loadIfNeeded, including the fallback after a null result.
        self.load_if_needed()
    }
    pub fn new() -> Result<Self> {
        let background = BackgroundThread::process_shared()?;
        let handler = background.handler().create_handler(false, false);
        let file = Arc::new(FileAccess { monitor: Monitor::new(),
            logger: Mutex::new(SystemConfigFileCommitEventLogger::new("display-state".to_owned())) });
        let handler = handler.typed(file.clone());
        Ok(Self { state: Mutex::new(State::default()), file, handler })
    }
    /// Caller holds the original DMS SyncRoot. No extra loaded/loading guard suppresses reentry.
    pub fn load_if_needed(&self) -> Result<()> {
        if !lock(&self.state).loaded {
            self.load()?;
            lock(&self.state).loaded = true;
        }
        Ok(())
    }
    fn load(&self) -> Result<()> {
        let _file_guard = self.file.monitor.enter();
        // Original clearState only clears remembered Wi-Fi displays. The currently admitted
        // empty list has no elements; display states, stable values and nits MUST NOT reset.
        let input = match open_atomic_read(Path::new(FILE)) {
            Ok(input) => input,
            Err(error) if is_file_not_found(&error) => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        let result = ResolvedReader::from_input_stream(input).map_err(Into::into)
            .and_then(|mut parser| self.load_from_xml(&mut parser));
        match result {
            Err(error) if error.downcast_ref::<io::Error>().map_or(false, |e|
                e.kind() != io::ErrorKind::OutOfMemory && native_framework::native_xml::is_sniff_io_error(e)
                    .unwrap_or_else(|| native_framework::native_atomic_file::is_io_error(e))) => {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                    &format!("Failed to load display manager persistent store data.: {error}"));
                // IOException/XmlPullParserException: clear only Wi-Fi, retain accepted prefix.
                Ok(())
            },
            other => other,
        }
    }
    fn load_from_xml(&self, parser: &mut ResolvedReader) -> Result<()> {
        let root = loop { match parser.next_event()? {
            Event::Start(element) => break element,
            Event::EndDocument => return Err(xml_error("No start tag found").into()), _ => {},
        } };
        if root.name != "display-manager-state" {
            return Err(xml_error(&format!("Unexpected start tag: found {}, expected display-manager-state", root.name)).into());
        }
        while let Some(element) = next_within(parser, root.depth)? {
            match element.name.as_str() {
                "remembered-wifi-displays" => while let Some(display) = next_within(parser, element.depth)? {
                    if display.name != "wifi-display" { continue; }
                    if display.string("deviceAddress").is_none() || display.string("deviceName").is_none() {
                        return Err(xml_error("Missing deviceAddress or deviceName attribute on wifi-display.").into());
                    }
                    return Err(Box::new(Unfinished("PersistentDataStore nonempty remembered WifiDisplay restore")));
                },
                "display-states" => while let Some(display) = next_within(parser, element.depth)? {
                    if display.name != "display" { continue; }
                    let id = display.string("unique-id").ok_or_else(|| xml_error("Missing unique-id attribute on display."))?;
                    if lock(&self.state).displays.contains_key(&id) { return Err(xml_error("Found duplicate display.").into()); }
                    let state = DisplayState::read(parser, display.depth)?;
                    // Original puts a child only after its entire loadFromXml returns.
                    lock(&self.state).displays.insert(id, state);
                },
                "stable-device-values" => while let Some(value) = next_within(parser, element.depth)? {
                    match value.name.as_str() {
                        "stable-display-width" => { let value = integer_or_zero(parser)?; lock(&self.state).stable_width = value; },
                        "stable-display-height" => { let value = integer_or_zero(parser)?; lock(&self.state).stable_height = value; },
                        _ => {},
                    }
                },
                "brightness-configurations" => configurations(parser, element.depth)?,
                "brightness-nits-for-default-display" => {
                    let value = native_float_client::parse(&next_text(parser)?)?;
                    lock(&self.state).brightness_nits = value;
                },
                _ => {},
            }
        }
        Ok(())
    }
    pub fn stable_display_size(&self) -> Result<(i32, i32)> {
        self.load_if_needed()?;
        let state = lock(&self.state); Ok((state.stable_width, state.stable_height))
    }
    pub fn set_stable_display_size(&self, width: i32, height: i32) -> Result<()> {
        self.load_if_needed()?;
        let mut state = lock(&self.state);
        if state.stable_width != width || state.stable_height != height {
            state.stable_width = width; state.stable_height = height; state.dirty = true;
        }
        Ok(())
    }
    pub fn save_if_needed(&self) -> Result<()> {
        if lock(&self.state).dirty {
            self.save()?;
            lock(&self.state).dirty = false;
        }
        Ok(())
    }
    fn save(&self) -> Result<()> {
        // The caller's SyncRoot excludes device mutations. The temporary values do not
        // escape this serialization; no Rust data borrow crosses shared-owner operations.
        let state = lock(&self.state).clone();
        let mut bytes = Vec::new();
        let serialized = (|| -> Result<()> {
            let mut xml = ResolvedSerializer::new(&mut bytes)?;
            xml.start_document()?;
            xml.start_tag("display-manager-state")?;
            xml.start_tag("remembered-wifi-displays")?; xml.end_tag("remembered-wifi-displays")?;
            xml.start_tag("display-states")?;
            for (id, value) in state.displays {
                xml.start_tag("display")?; xml.attribute("unique-id", &id)?;
                element(&mut xml, "color-mode", &value.color.to_string())?;
                xml.start_tag("brightness-value")?;
                if !value.brightness.is_nan() { xml.text(&native_float_client::to_string(value.brightness))?; }
                xml.end_tag("brightness-value")?;
                xml.start_tag("brightness-configurations")?; xml.end_tag("brightness-configurations")?;
                element(&mut xml, "resolution-width", &value.width.to_string())?;
                element(&mut xml, "resolution-height", &value.height.to_string())?;
                element(&mut xml, "refresh-rate", &native_float_client::to_string(value.refresh_rate))?;
                xml.end_tag("display")?;
            }
            xml.end_tag("display-states")?;
            xml.start_tag("stable-device-values")?;
            if state.stable_width > 0 && state.stable_height > 0 {
                element(&mut xml, "stable-display-width", &state.stable_width.to_string())?;
                element(&mut xml, "stable-display-height", &state.stable_height.to_string())?;
            }
            xml.end_tag("stable-device-values")?;
            xml.start_tag("brightness-configurations")?; xml.end_tag("brightness-configurations")?;
            element(&mut xml, "brightness-nits-for-default-display", &native_float_client::to_string(state.brightness_nits))?;
            xml.end_tag("display-manager-state")?; xml.end_document()
        })();
        if let Err(error) = serialized {
            if !native_framework::native_xml::serializer::is_io_error(&*error) { return Err(error); }
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                &format!("Failed to process the XML serializer.: {error}"));
            return Ok(());
        }
        self.handler.handler().remove_callbacks_and_messages(None)?;
        match self.handler.send(bytes, MessageOptions { callback_token: Some(CallbackToken::new()), ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
    pub fn color_mode(&self, device: &dyn DisplayDevice) -> Result<i32> {
        if !device.has_stable_unique_id() { return Ok(-1); }
        self.load_if_needed()?;
        Ok(lock(&self.state).displays.get(device.unique_id()).map_or(-1, |s| s.color))
    }
    pub fn brightness(&self, device: Option<&dyn DisplayDevice>) -> Result<f32> {
        let Some(device) = device.filter(|device| device.has_stable_unique_id()) else { return Ok(f32::NAN); };
        self.load_if_needed()?;
        Ok(lock(&self.state).displays.get(device.unique_id()).map_or(f32::NAN, |state| state.brightness))
    }
    pub fn set_brightness(&self, device: Option<&dyn DisplayDevice>, brightness: f32) -> Result<bool> {
        let Some(device) = device.filter(|device| device.has_stable_unique_id()) else { return Ok(false); };
        self.load_if_needed()?;
        let mut state = lock(&self.state);
        if !state.displays.contains_key(device.unique_id()) {
            state.displays.insert(device.unique_id().to_owned(), DisplayState::default());
            state.dirty = true;
        }
        let display = state.displays.get_mut(device.unique_id()).unwrap();
        if display.brightness == brightness { return Ok(false); }
        display.brightness = brightness;
        state.dirty = true;
        Ok(true)
    }
    // Unlike getDisplayState, these two original methods do NOT call loadIfNeeded.
    pub fn brightness_nits_for_default_display(&self) -> f32 { lock(&self.state).brightness_nits }
    pub fn set_brightness_nits_for_default_display(&self, nits: f32) -> bool {
        let mut state = lock(&self.state);
        if state.brightness_nits == nits { return false; }
        state.brightness_nits = nits;
        state.dirty = true;
        true
    }
    pub fn set_color_mode(&self, device: &dyn DisplayDevice, color: i32) -> Result<bool> {
        if !device.has_stable_unique_id() { return Ok(false); }
        self.load_if_needed()?;
        let mut state = lock(&self.state);
        if !state.displays.contains_key(device.unique_id()) {
            state.displays.insert(device.unique_id().to_owned(), DisplayState::default()); state.dirty = true;
        }
        let value = state.displays.get_mut(device.unique_id()).unwrap();
        if value.color == color { return Ok(false); }
        value.color = color; state.dirty = true; Ok(true)
    }
    pub fn preferred_resolution(&self, device: Option<&dyn DisplayDevice>) -> Result<Option<(i32, i32)>> {
        let device = match device.filter(|d| d.has_stable_unique_id()) { Some(d) => d, None => return Ok(None) };
        self.load_if_needed()?;
        Ok(lock(&self.state).displays.get(device.unique_id()).map(|s| (s.width, s.height)))
    }
    pub fn set_preferred_resolution(&self, device: &dyn DisplayDevice, width: i32, height: i32) -> Result<bool> {
        if !device.has_stable_unique_id() { return Ok(false); }
        self.load_if_needed()?;
        let mut state = lock(&self.state);
        if !state.displays.contains_key(device.unique_id()) {
            state.displays.insert(device.unique_id().to_owned(), DisplayState::default()); state.dirty = true;
        }
        let value = state.displays.get_mut(device.unique_id()).unwrap();
        if value.width == width && value.height == height { return Ok(false); }
        value.width = width; value.height = height; state.dirty = true; Ok(true)
    }
    pub fn set_preferred_refresh_rate(&self, device: &dyn DisplayDevice, refresh_rate: f32) -> Result<bool> {
        if !device.has_stable_unique_id() { return Ok(false); }
        self.load_if_needed()?;
        let mut state = lock(&self.state);
        if !state.displays.contains_key(device.unique_id()) {
            state.displays.insert(device.unique_id().to_owned(), DisplayState::default()); state.dirty = true;
        }
        let value = state.displays.get_mut(device.unique_id()).unwrap();
        if value.refresh_rate == refresh_rate { return Ok(false); }
        value.refresh_rate = refresh_rate; state.dirty = true; Ok(true)
    }
    pub fn preferred_refresh_rate(&self, device: Option<&dyn DisplayDevice>) -> Result<f32> {
        let device = match device.filter(|d| d.has_stable_unique_id()) { Some(d) => d, None => return Ok(f32::NAN) };
        self.load_if_needed()?;
        Ok(lock(&self.state).displays.get(device.unique_id()).map_or(f32::NAN, |s| s.refresh_rate))
    }
}
fn element(xml: &mut ResolvedSerializer<'_>, name: &str, text: &str) -> Result<()> {
    xml.start_tag(name)?; xml.text(text)?; xml.end_tag(name)
}
impl DisplayState {
    fn read(parser: &mut ResolvedReader, depth: usize) -> Result<Self> {
        let mut result = Self::default();
        while let Some(element) = next_within(parser, depth)? {
            match element.name.as_str() {
                "color-mode" => result.color = integer(parser)?,
                "brightness-value" => result.brightness = native_float_client::parse(&next_text(parser)?).unwrap_or(f32::NAN),
                "brightness-configurations" => configurations(parser, element.depth)?,
                "resolution-width" => result.width = integer(parser)?,
                "resolution-height" => result.height = integer(parser)?,
                "refresh-rate" => result.refresh_rate = native_float_client::parse(&next_text(parser)?)?,
                _ => {},
            }
        }
        Ok(result)
    }
}
fn configurations(parser: &mut ResolvedReader, depth: usize) -> Result<()> {
    while let Some(element) = next_within(parser, depth)? {
        if element.name == "brightness-configuration" {
            return Err(Box::new(Unfinished("BrightnessConfiguration nonempty curve restore")));
        }
    }
    Ok(())
}
fn next_within(parser: &mut ResolvedReader, depth: usize) -> Result<Option<Element>> {
    loop { match parser.next_event()? {
        Event::Start(element) if element.depth == depth + 1 => return Ok(Some(element)),
        Event::End { depth: end, .. } if end <= depth => return Ok(None),
        Event::EndDocument => return Ok(None), _ => {},
    } }
}
fn next_text(parser: &mut ResolvedReader) -> Result<String> {
    let mut text = String::new();
    loop { match parser.next_event()? {
        Event::Text(part) => text.push_str(&part),
        Event::End { .. } => return Ok(text),
        _ => return Err(xml_error("END_TAG expected").into()),
    } }
}
#[derive(Debug)]
struct NumberFormat(String);
impl std::fmt::Display for NumberFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "For input string: \"{}\"", self.0) }
}
impl std::error::Error for NumberFormat {}
fn integer(parser: &mut ResolvedReader) -> Result<i32> {
    let text = next_text(parser)?;
    native_decimal_parse::i32_from_utf16(&text.to_utf16_vec())
        .ok_or_else(|| Box::new(NumberFormat(text)) as _)
}
fn integer_or_zero(parser: &mut ResolvedReader) -> Result<i32> {
    // nextText IOException/XML errors escape; only Integer.parseInt's NFE becomes zero.
    let text = next_text(parser)?;
    Ok(native_decimal_parse::i32_from_utf16(&text.to_utf16_vec()).unwrap_or(0))
}
