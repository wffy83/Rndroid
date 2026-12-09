// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! InputManagerService ConfigurationProcessor and its one association monitor.
//! The native Reader/Dispatcher owns its own policy snapshot; this is the original
//! Framework-side producer, not an inputflinger replacement or a second cache.
#![allow(missing_docs)]

#[cfg(native_services_image)]
use native_framework::native_core_oj::native_decimal_parse;

#[cfg(target_os = "android")]
use native_framework::native_core_oj::native_file_input_stream as file_stream;
#[cfg(not(target_os = "android"))]
use native_file_input_stream_client as file_stream;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_environment_root::{partition_path, Partition};
use file_stream::FileInputStream;
use native_file_path_client::FilePath;
use native_framework::native_xml::{Element, Event, ResolvedReader};
use std::collections::HashMap;
use std::error::Error;
use std::io;
use std::sync::{Mutex, MutexGuard};

mod reader_configuration;
mod native_manager;
mod binder_service;
mod gesture_monitor;
mod local_service;
pub(crate) use local_service::{DisplayViewport, InputManagerInternal, get_input_manager_internal};
mod persistent_data_store;
mod keyboard_layout_scan;
mod service_constructor;
mod input_settings_observer;
mod resources {
    include!(concat!(env!("OUT_DIR"), "/input_configuration_resource_ids.rs"));
}
pub use reader_configuration::{apply_dispatcher_configuration, apply_reader_configuration};
use native_manager::NativeInputManagerOwner;
pub use service_constructor::{
    InputManagerService,
    UnhandledKey,
    WindowManagerCallbacks,
    WiredAccessoryCallbacks,
};

const TAG: &str = "InputManager";
const PROCESSOR_TAG: &str = "ConfigurationProcessor";
const PORT_FILE: &str = "etc/input-port-associations.xml";
const EXCLUDED_FILE: &str = "etc/excluded-input-devices.xml";

type Failure = Box<dyn Error + Send + Sync>;
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

// XmlUtils.beginDocument/nextElement ignore non-start events. The first other start tag ends
// ConfigurationProcessor's consecutive-element loop, rather than being skipped or recursed.
fn next_element(parser: &mut ResolvedReader) -> io::Result<Option<Element>> {
    loop {
        match parser.next_event()? {
            Event::Start(element) => return Ok(Some(element)),
            Event::EndDocument => return Ok(None),
            _ => {}
        }
    }
}
fn begin_document(parser: &mut ResolvedReader, expected: &str) -> io::Result<()> {
    match next_element(parser)? {
        Some(element) if element.name == expected => Ok(()),
        Some(element) => Err(io::Error::new(io::ErrorKind::InvalidData,
            format!("Unexpected start tag: found {}, expected {expected}", element.name))),
        None => Err(io::Error::new(io::ErrorKind::InvalidData, "No start tag found")),
    }
}
fn parse_ports(parser: &mut ResolvedReader) -> io::Result<HashMap<String, i32>> {
    begin_document(parser, "ports")?;
    let mut associations = HashMap::new();
    while let Some(element) = next_element(parser)? {
        if element.name != "port" { break; }
        let input = element.string("input").unwrap_or_default();
        let display = element.utf16("display").unwrap_or_default();
        if input.is_empty() || display.is_empty() {
            native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, PROCESSOR_TAG,
                "Ignoring incomplete entry", None);
            continue;
        }
        match native_decimal_parse::u32_unsigned_from_utf16(&display) {
            Some(port) => { associations.insert(input, port as i32); }
            None => { native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, PROCESSOR_TAG,
                "Display port should be an integer", None); }
        }
    }
    Ok(associations)
}
fn parse_excluded(parser: &mut ResolvedReader) -> io::Result<Vec<String>> {
    begin_document(parser, "devices")?;
    let mut names = Vec::new();
    while let Some(element) = next_element(parser)? {
        if element.name != "device" { break; }
        if let Some(name) = element.string("name") { names.push(name); }
    }
    Ok(names)
}

enum FileRead<T> { Missing, Value(T), Failed(Failure) }
fn read_file<T>(path: &FilePath, parse: fn(&mut ResolvedReader) -> io::Result<T>) -> FileRead<T> {
    let stream = match FileInputStream::open(path.as_utf16()) {
        Ok(stream) => stream,
        Err(error) if error.is_file_not_found() => return FileRead::Missing,
        Err(error) => return FileRead::Failed(Box::new(error)),
    };
    let parsed = ResolvedReader::from_borrowed_input_stream(&stream)
        .and_then(|mut parser| parse(&mut parser));
    let closed = stream.close();
    match parsed {
        Err(error) => FileRead::Failed(Box::new(error)),
        Ok(value) => match closed {
            Ok(()) => FileRead::Value(value),
            Err(error) => FileRead::Failed(Box::new(error)),
        },
    }
}
fn config_file(partition: Partition, name: &str) -> Result<FilePath, Failure> {
    let root = FilePath::new(Some(partition_path(partition)?))?;
    Ok(root.child(Some(&name.to_utf16_vec()))?)
}
fn log_read_failure(path: &FilePath, error: &Failure) {
    let absolute = path.absolute_file().ok();
    let units = absolute.as_ref().unwrap_or(path).as_utf16();
    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG,
        &format!("Could not parse '{}'\n{error}", String::from_utf16_lossy(units)));
}

/// Original constructor-only vendor config read, before InputManager's native init.
pub fn load_static_port_associations() -> Result<HashMap<String, i32>, Failure> {
    let path = config_file(Partition::Vendor, PORT_FILE)?;
    Ok(match read_file(&path, parse_ports) {
        FileRead::Missing => HashMap::new(),
        FileRead::Value(values) => values,
        FileRead::Failed(error) => { log_read_failure(&path, &error); HashMap::new() }
    })
}

/// Original Reader callback reads system, then vendor, independently retaining a valid first
/// file when the second file is absent or malformed. Duplicated device names remain duplicated.
pub fn load_excluded_device_names() -> Result<Vec<String>, Failure> {
    let mut names = Vec::new();
    // Java constructs the two-entry File[] before entering the read loop. A failure resolving
    // the vendor root must not occur after opening/parsing the system file.
    let paths = [config_file(Partition::Root, EXCLUDED_FILE)?,
        config_file(Partition::Vendor, EXCLUDED_FILE)?];
    for path in paths {
        match read_file(&path, parse_excluded) {
            FileRead::Missing => (),
            FileRead::Value(values) => names.extend(values),
            FileRead::Failed(error) => log_read_failure(&path, &error),
        }
    }
    Ok(names)
}

#[derive(Default)]
struct RuntimeAssociations {
    ports: HashMap<String, i32>,
    unique_ids: HashMap<String, String>,
    device_types: HashMap<String, String>,
    keyboard_layouts: HashMap<String, String>,
}

/// One mAssociationsLock-equivalent for InputManagerService's four runtime maps. Permission,
/// null checks and native Reader refresh remain at the original Binder/LocalService caller.
pub struct InputAssociations {
    static_ports: HashMap<String, i32>,
    runtime: Mutex<RuntimeAssociations>,
}
impl InputAssociations {
    pub fn new(static_ports: HashMap<String, i32>) -> Self {
        Self { static_ports, runtime: Mutex::new(RuntimeAssociations::default()) }
    }
    /// Watchdog checks the same mAssociationsLock that protects all four runtime maps.
    pub fn monitor(&self) { drop(lock(&self.runtime)); }
    pub fn put_port(&self, input: String, display: i32) { lock(&self.runtime).ports.insert(input, display); }
    pub fn remove_port(&self, input: &str) { lock(&self.runtime).ports.remove(input); }
    pub fn put_unique_id(&self, input: String, display: String) { lock(&self.runtime).unique_ids.insert(input, display); }
    pub fn remove_unique_id(&self, input: &str) { lock(&self.runtime).unique_ids.remove(input); }
    pub fn put_device_type(&self, input: String, kind: String) { lock(&self.runtime).device_types.insert(input, kind); }
    pub fn remove_device_type(&self, input: &str) { lock(&self.runtime).device_types.remove(input); }
    pub fn put_keyboard_layout(&self, input: String, language: &str, layout_type: &str) {
        lock(&self.runtime).keyboard_layouts.insert(input, format!("{language},{layout_type}"));
    }
    pub fn remove_keyboard_layout(&self, input: &str) { lock(&self.runtime).keyboard_layouts.remove(input); }
    /// Java copies static HashMap and putAll(runtime) under mAssociationsLock. The C++
    /// Reader callback then formats each Integer and validates it with ParseUint<uint8_t>;
    /// retain the raw values here for Java-side query/dump and original C++ validation.
    pub fn merged_port_associations(&self) -> HashMap<String, i32> {
        let mut merged = self.static_ports.clone();
        merged.extend(lock(&self.runtime).ports.clone());
        merged
    }
    pub fn unique_ids(&self) -> HashMap<String, String> { lock(&self.runtime).unique_ids.clone() }
    pub fn device_types(&self) -> HashMap<String, String> { lock(&self.runtime).device_types.clone() }
    pub fn keyboard_layouts(&self) -> HashMap<String, String> { lock(&self.runtime).keyboard_layouts.clone() }
}
