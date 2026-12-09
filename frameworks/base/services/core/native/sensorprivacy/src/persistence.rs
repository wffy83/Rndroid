// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PersistedState and AllSensorStateController storage, at their original two AtomicFiles.
use super::{Failure, Key, SensorState, StateMap, log_error, now};
use native_framework::native_atomic_file as atomic;
use native_framework::native_xml::{Element, Event, ResolvedReader, serializer::ResolvedSerializer};
use std::{collections::BTreeMap, io, path::{Path, PathBuf}};

const ROOT: &str = "sensor-privacy";
const ALL_ROOT: &str = "all-sensor-privacy";

pub(crate) struct Files { pub all: PathBuf, pub toggles: PathBuf }
impl Files {
    pub fn new() -> Result<Self, Failure> {
        let directory = native_framework::native_environment_root::data_system_platform_path()?;
        Ok(Self { all: directory.join("sensor_privacy.xml"),
            toggles: directory.join("sensor_privacy_impl.xml") })
    }

    pub fn read_all(&self) -> Result<bool, Failure> {
        if !atomic::atomic_file_exists(&self.all)? { return Ok(false); }
        let result = read(&self.all, |parser| {
            let mut enabled = false;
            while let Some(element) = next_element(parser)? {
                match element.name.as_str() {
                    ALL_ROOT => { enabled |= element.boolean("enabled", false); break; },
                    ROOT => enabled |= element.boolean("enabled", false),
                    "user" if element.integer("id", -1) == 0 => enabled |= element.boolean("enabled", false),
                    _ => {},
                }
            }
            Ok(enabled)
        });
        match result {
            Ok(enabled) => Ok(enabled),
            Err(error) if catches_read(&error) => {
                log_error("AllSensorStateController", &format!("Caught an exception reading the state from storage: {error}"));
                Ok(false) // Original all-sensor read does not delete the failed input.
            }
            Err(error) => Err(error.into()),
        }
    }

    pub fn read_toggles(&self, user_ids: &dyn Fn() -> Result<Vec<i32>, Failure>) -> Result<StateMap, Failure> {
        let mut file = &self.toggles;
        if !atomic::atomic_file_exists(file)? && atomic::atomic_file_exists(&self.all)? {
            match read(&self.all, |parser| begin_document(parser).map(|_| ())) {
                Ok(()) => file = &self.all,
                Err(error) if is_parse_error(&error) => {}, // New all-sensor format: no migration.
                Err(error) if catches_read(&error) => {
                    log_error("PersistedState", &format!("Caught an exception reading the state from storage: {error}"));
                    atomic::delete_atomic_file(&self.all)?;
                }
                Err(error) => return Err(error.into()),
            }
        }
        if !atomic::atomic_file_exists(file)? { return Ok(StateMap::default()); }
        let parsed = read(file, parse_states);
        let parsed = match parsed {
            Ok(value) => value,
            Err(error) if catches_persisted_read(&error) => {
                log_error("PersistedState", &format!("Caught an exception reading the state from storage: {error}"));
                atomic::delete_atomic_file(file)?;
                return Ok(StateMap::default());
            }
            Err(error) => return Err(error.into()),
        };
        // Upgrades occur after closing the input, as in readState. User authority is queried
        // only for v0; v1/v2 restoration never expands UserManager work.
        Ok(match parsed {
            Parsed::Current(states) => states,
            Parsed::Version1(states) => upgrade_v1(states),
            Parsed::Version0(states) => {
                let users = user_ids().unwrap_or_else(|error| {
                    log_error("PersistedState", &format!("Unable to get users. {error}"));
                    vec![0] // Original migration catch, not an inferred product user list.
                });
                let mut version1 = BTreeMap::new();
                for user in users {
                    for (&sensor, state) in &states {
                        version1.insert((user, sensor), SensorState::new(state.enabled()));
                    }
                }
                upgrade_v1(version1)
            }
        })
    }

    pub fn write_all(&self, enabled: bool) -> Result<(), Failure> {
        write(&self.all, "AllSensorStateController", |writer| {
            writer.start_tag(ALL_ROOT)?;
            writer.attribute_boolean("enabled", enabled)?;
            writer.end_tag(ALL_ROOT)
        })
    }
    pub fn write_toggles(&self, states: &StateMap) -> Result<(), Failure> {
        write(&self.toggles, "PersistedState", |writer| {
            writer.start_tag(ROOT)?;
            writer.attribute_int("persistence-version", 2)?;
            writer.attribute_int("version", 2)?;
            for (key, state) in &states.0 {
                if key.toggle_type != 1 { continue; } // Hardware state is restored by hardware.
                writer.start_tag("sensor-state")?;
                writer.attribute_int("toggle-type", key.toggle_type)?;
                writer.attribute_int("user-id", key.user_id)?;
                writer.attribute_int("sensor", key.sensor)?;
                writer.attribute_int("state-type", state.state_type)?;
                writer.attribute_long("last-change", state.last_change)?;
                writer.end_tag("sensor-state")?;
            }
            writer.end_tag(ROOT)
        })
    }
}

enum Parsed { Version0(BTreeMap<i32, SensorState>), Version1(BTreeMap<(i32, i32), SensorState>), Current(StateMap) }
fn parse_states(parser: &mut ResolvedReader) -> io::Result<Parsed> {
    let root = begin_document(parser)?;
    let persistence = root.integer("persistence-version", 0);
    let version = root.integer("version", persistence);
    if !(0..=2).contains(&persistence) {
        return Err(parse_error(format!("Unknown persistence version: {persistence}. Deleting.")));
    }
    // PVersion0 ignores the version attribute entirely.
    if persistence != 0 && version != persistence {
        return Err(parse_error(format!("Only version {persistence} supported")));
    }
    let (mut v0, mut v1, mut v2) = (BTreeMap::new(), BTreeMap::new(), StateMap::default());
    while let Some(element) = next_element(parser)? {
        match persistence {
            0 if element.name == "individual-sensor-privacy" => {
                v0.insert(integer(&element, "sensor")?, SensorState::new(element.boolean("enabled", false)));
                skip_tag(parser, element.depth)?;
            }
            1 if element.name == "user" => {
                let user = integer(&element, "id")?;
                loop {
                    match parser.next_event()? {
                        Event::End { depth, .. } if depth == element.depth => break,
                        Event::EndDocument => break,
                        Event::Start(child) if child.name == "individual-sensor-privacy" => {
                            let enabled = child.optional_boolean("enabled")
                                .ok_or_else(|| parse_error("invalid or missing enabled"))?;
                            v1.insert((user, integer(&child, "sensor")?), SensorState::new(enabled));
                        }
                        _ => {},
                    }
                }
            }
            2 if element.name == "sensor-state" => {
                let key = Key { toggle_type: integer(&element, "toggle-type")?,
                    user_id: integer(&element, "user-id")?, sensor: integer(&element, "sensor")? };
                let state_type = integer(&element, "state-type")?;
                let last_change = element.attributes.iter().find(|a| a.name == "last-change")
                    .and_then(|a| a.value.as_i64()).ok_or_else(|| parse_error("invalid or missing last-change"))?;
                v2.insert(key, SensorState { state_type, last_change: now().min(last_change) });
            }
            2 => skip_tag(parser, element.depth)?,
            _ => {},
        }
    }
    Ok(match persistence { 0 => Parsed::Version0(v0), 1 => Parsed::Version1(v1), _ => Parsed::Current(v2) })
}
fn upgrade_v1(states: BTreeMap<(i32, i32), SensorState>) -> StateMap {
    let mut result = StateMap::default();
    for ((user_id, sensor), state) in states {
        result.insert(Key { toggle_type: 1, user_id, sensor }, SensorState {
            state_type: state.state_type, last_change: now().min(state.last_change) });
    }
    result
}
fn next_element(parser: &mut ResolvedReader) -> io::Result<Option<Element>> {
    loop { match parser.next_event()? { Event::Start(element) => return Ok(Some(element)),
        Event::EndDocument => return Ok(None), _ => {} } }
}
fn begin_document(parser: &mut ResolvedReader) -> io::Result<Element> {
    match next_element(parser)? {
        Some(root) if root.name == ROOT => Ok(root),
        Some(root) => Err(parse_error(format!("Unexpected start tag: found {}, expected {ROOT}", root.name))),
        None => Err(parse_error("No start tag found")),
    }
}
fn skip_tag(parser: &mut ResolvedReader, outer: usize) -> io::Result<()> {
    loop { match parser.next_event()? {
        Event::End { depth, .. } if depth == outer => return Ok(()),
        Event::EndDocument => return Ok(()), _ => {},
    } }
}
fn integer(element: &Element, name: &str) -> io::Result<i32> {
    element.attributes.iter().find(|a| a.name == name).and_then(|a| a.value.as_i32())
        .ok_or_else(|| parse_error(format!("invalid or missing {name}")))
}
fn parse_error(message: impl Into<String>) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, message.into()) }
fn is_parse_error(error: &io::Error) -> bool { primary(error).kind() == io::ErrorKind::InvalidData }
fn catches_read(error: &io::Error) -> bool {
    let error = primary(error);
    error.kind() != io::ErrorKind::OutOfMemory && native_framework::native_xml::is_sniff_io_error(error)
        .unwrap_or_else(|| atomic::is_io_error(error))
}
// Only readState's second try catches RuntimeException. The migration probe and all-sensor
// reader still catch IOException/XmlPullParserException only. Keep that distinction intact.
fn catches_persisted_read(error: &io::Error) -> bool {
    let error = primary(error);
    catches_read(error) || native_framework::native_xml::is_sniff_runtime_exception(error)
        .unwrap_or_else(|| atomic::is_runtime_exception(error))
}

#[derive(Debug)]
struct ReadFailure { primary: io::Error, close: io::Error }
impl std::fmt::Display for ReadFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}; suppressed close: {}", self.primary, self.close)
    }
}
impl std::error::Error for ReadFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> { Some(&self.primary) }
}
fn primary(error: &io::Error) -> &io::Error {
    error.get_ref().and_then(|e| e.downcast_ref::<ReadFailure>()).map_or(error, |e| &e.primary)
}
fn read<T>(file: &Path, parse: impl FnOnce(&mut ResolvedReader) -> io::Result<T>) -> io::Result<T> {
    let input = atomic::open_atomic_read(file)?;
    let parsed = ResolvedReader::from_borrowed_input_stream(&input.0).and_then(|mut parser| parse(&mut parser));
    let closed = input.close().map_err(|e| e.into_io());
    match (parsed, closed) {
        (Ok(value), Ok(())) => Ok(value),
        (Err(primary), Err(close)) => Err(io::Error::new(primary.kind(), ReadFailure { primary, close })),
        (Err(error), _) | (_, Err(error)) => Err(error),
    }
}
fn write(file: &Path, tag: &str, contents: impl FnOnce(&mut ResolvedSerializer<'_>) -> Result<(), Failure>)
    -> Result<(), Failure> {
    let mut output = None;
    let result: Result<(), Failure> = (|| {
        output = Some(atomic::start_atomic_write(file)?.0);
        {
            let mut writer = ResolvedSerializer::new(output.as_mut().unwrap())?;
            writer.start_document_with_indent(false)?;
            contents(&mut writer)?;
            writer.end_document()?;
        }
        atomic::finish_atomic_write(file, output.as_ref().unwrap())?;
        Ok(())
    })();
    match result {
        Err(error) if write_catch(error.as_ref()) => {
            log_error(tag, &format!("Caught an exception persisting the sensor privacy state: {error}"));
            if let Some(output) = &output { atomic::fail_atomic_write(file, output)?; }
            Ok(())
        }
        result => result,
    }
}
fn write_catch(error: &(dyn std::error::Error + 'static)) -> bool {
    error.downcast_ref::<io::Error>().map_or_else(|| native_framework::native_xml::serializer::is_io_error(error), catches_read)
}
