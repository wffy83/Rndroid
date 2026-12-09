// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#[cfg(target_os = "android")]
use native_framework::android_binary_xml;

use super::{default_settings_path, OverlayIdentifier, OverlayState, PersistedOverlay};
use android_binary_xml::{AttributeValue, Event, Reader, Writer};
use native_framework::native_atomic_file::{
    fail_atomic_write, finish_atomic_write, open_atomic_read, start_atomic_write,
};
use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use xml::reader::{EventReader, XmlEvent as ReaderEvent};
use xml::writer::{EmitterConfig, XmlEvent as WriterEvent};

const ROOT: &str = "overlays";
const ITEM: &str = "item";
const CURRENT_VERSION: i32 = 4;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct OverlaySettingsStore {
    path: PathBuf,
    write_binary_xml: bool,
}

impl OverlaySettingsStore {
    pub(super) fn for_data_root(data_root: impl AsRef<Path>, write_binary_xml: bool) -> Self {
        Self {
            path: default_settings_path(data_root),
            write_binary_xml,
        }
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// AtomicFile recovery accepts Android Binary XML and upgrade-compatible text XML.
    pub(super) fn load(&self) -> Result<Vec<PersistedOverlay>, String> {
        let mut input = match open_atomic_read(&self.path) {
            Ok(input) => input,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(format!("open Overlay settings: {error}")),
        };
        let mut bytes = Vec::new();
        input
            .read_to_end(&mut bytes)
            .map_err(|error| format!("read Overlay settings: {error}"))?;
        if bytes.starts_with(b"ABX\0") {
            parse_abx(&bytes)
        } else {
            parse_text(&bytes)
        }
    }

    pub(super) fn write<'a>(
        &self,
        records: impl Iterator<Item = &'a PersistedOverlay>,
    ) -> Result<(), String> {
        let records = records.collect::<Vec<_>>();
        let (mut output, _) = start_atomic_write(&self.path)
            .map_err(|error| format!("start Overlay AtomicFile: {error}"))?;
        let encoded = if self.write_binary_xml {
            write_abx(&mut output, &records)
        } else {
            write_text(&mut output, &records)
        }
        .and_then(|()| output.flush());
        if let Err(error) = encoded {
            if native_framework::native_atomic_file::is_io_error(&error) {
                fail_atomic_write(&self.path, &output).map_err(|error| error.to_string())?;
            }
            return Err(format!("write Overlay settings: {error}"));
        }
        finish_atomic_write(&self.path, &output).map_err(|error| error.to_string())
    }
}

#[derive(Default)]
struct SettingsParser {
    root_seen: bool,
    records: Vec<PersistedOverlay>,
}

impl SettingsParser {
    fn start(
        &mut self,
        name: &str,
        attributes: &BTreeMap<String, AttributeValue>,
    ) -> Result<(), String> {
        match name {
            ROOT => {
                if self.root_seen {
                    return Err("duplicate overlays root".to_owned());
                }
                let version = required_i32(attributes, "version")?;
                match version {
                    3 | CURRENT_VERSION => {}
                    0..=2 => {
                        return Err(format!("old Overlay settings version {version}; ignoring"));
                    }
                    _ => {
                        return Err(format!("unrecognized Overlay settings version {version}"));
                    }
                }
                self.root_seen = true;
            }
            ITEM if self.root_seen => self.records.push(parse_item(attributes)?),
            _ => {}
        }
        Ok(())
    }

    fn finish(self) -> Result<Vec<PersistedOverlay>, String> {
        if self.root_seen {
            Ok(self.records)
        } else {
            Err("missing overlays root".to_owned())
        }
    }
}

fn parse_item(attributes: &BTreeMap<String, AttributeValue>) -> Result<PersistedOverlay, String> {
    Ok(PersistedOverlay {
        identifier: OverlayIdentifier::new(
            required_string(attributes, "packageName")?,
            optional_string(attributes, "overlayName"),
        )?,
        user_id: required_u32(attributes, "userId")?,
        target_package_name: required_string(attributes, "targetPackageName")?,
        target_overlayable_name: optional_string(attributes, "targetOverlayableName"),
        base_code_path: required_string(attributes, "baseCodePath")?,
        state: OverlayState::from_persisted(required_i32(attributes, "state")?)?,
        enabled: optional_bool(attributes, "isEnabled").unwrap_or(false),
        mutable: !optional_bool(attributes, "isStatic").unwrap_or(false),
        priority: required_i32(attributes, "priority")?,
        category: optional_string(attributes, "category"),
        fabricated: optional_bool(attributes, "fabricated").unwrap_or(false),
    })
}

fn parse_abx(bytes: &[u8]) -> Result<Vec<PersistedOverlay>, String> {
    let mut reader = Reader::new(bytes).map_err(|error| error.to_string())?;
    let mut parser = SettingsParser::default();
    loop {
        let event = reader.next_event().map_err(|error| error.to_string())?;
        let done = event == Event::EndDocument;
        if let Event::Start(element) = event {
            parser.start(&element.name, &element.attributes)?;
        }
        if done {
            break;
        }
    }
    parser.finish()
}

fn parse_text(bytes: &[u8]) -> Result<Vec<PersistedOverlay>, String> {
    let mut parser = SettingsParser::default();
    for event in EventReader::new(bytes) {
        if let ReaderEvent::StartElement {
            name, attributes, ..
        } = event.map_err(|error| error.to_string())?
        {
            let attributes = attributes
                .into_iter()
                .map(|attribute| {
                    (
                        attribute.name.local_name,
                        AttributeValue::String(attribute.value),
                    )
                })
                .collect();
            parser.start(&name.local_name, &attributes)?;
        }
    }
    parser.finish()
}

fn write_abx(output: &mut impl Write, records: &[&PersistedOverlay]) -> io::Result<()> {
    let mut writer = Writer::new(output)?;
    writer.start_document()?;
    writer.start_tag(ROOT)?;
    writer.attribute_int("version", CURRENT_VERSION)?;
    for record in records {
        writer.start_tag(ITEM)?;
        writer.attribute_string("packageName", record.identifier.package_name())?;
        if let Some(name) = record.identifier.overlay_name() {
            writer.attribute_string("overlayName", name)?;
        }
        writer.attribute_int(
            "userId",
            i32::try_from(record.user_id).map_err(range_error)?,
        )?;
        writer.attribute_string("targetPackageName", &record.target_package_name)?;
        if let Some(name) = &record.target_overlayable_name {
            writer.attribute_string("targetOverlayableName", name)?;
        }
        writer.attribute_string("baseCodePath", &record.base_code_path)?;
        writer.attribute_int("state", record.state as i32)?;
        writer.attribute_boolean("isEnabled", record.enabled)?;
        writer.attribute_boolean("isStatic", !record.mutable)?;
        writer.attribute_int("priority", record.priority)?;
        if let Some(category) = &record.category {
            writer.attribute_string("category", category)?;
        }
        writer.attribute_boolean("fabricated", record.fabricated)?;
        writer.end_tag(ITEM)?;
    }
    writer.end_tag(ROOT)?;
    writer.end_document()
}

fn write_text(output: &mut impl Write, records: &[&PersistedOverlay]) -> io::Result<()> {
    let mut writer = EmitterConfig::new()
        .perform_indent(true)
        .write_document_declaration(true)
        .create_writer(output);
    writer
        .write(WriterEvent::start_element(ROOT).attr("version", "4"))
        .map_err(xml_error)?;
    for record in records {
        let user_id = record.user_id.to_string();
        let state = (record.state as i32).to_string();
        let enabled = record.enabled.to_string();
        let is_static = (!record.mutable).to_string();
        let priority = record.priority.to_string();
        let fabricated = record.fabricated.to_string();
        let mut item = WriterEvent::start_element(ITEM)
            .attr("packageName", record.identifier.package_name())
            .attr("userId", &user_id)
            .attr("targetPackageName", &record.target_package_name)
            .attr("baseCodePath", &record.base_code_path)
            .attr("state", &state)
            .attr("isEnabled", &enabled)
            .attr("isStatic", &is_static)
            .attr("priority", &priority)
            .attr("fabricated", &fabricated);
        if let Some(name) = record.identifier.overlay_name() {
            item = item.attr("overlayName", name);
        }
        if let Some(name) = &record.target_overlayable_name {
            item = item.attr("targetOverlayableName", name);
        }
        if let Some(category) = &record.category {
            item = item.attr("category", category);
        }
        writer.write(item).map_err(xml_error)?;
        writer
            .write(WriterEvent::end_element())
            .map_err(xml_error)?;
    }
    writer.write(WriterEvent::end_element()).map_err(xml_error)
}

fn required_string(
    attributes: &BTreeMap<String, AttributeValue>,
    name: &str,
) -> Result<String, String> {
    attributes
        .get(name)
        .and_then(AttributeValue::as_string)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("Overlay settings missing {name}"))
}

fn optional_string(attributes: &BTreeMap<String, AttributeValue>, name: &str) -> Option<String> {
    attributes
        .get(name)
        .and_then(AttributeValue::as_string)
        .filter(|value| !value.is_empty())
}

fn required_i32(attributes: &BTreeMap<String, AttributeValue>, name: &str) -> Result<i32, String> {
    attributes
        .get(name)
        .and_then(|value| value.as_i32().or_else(|| value.as_string()?.parse().ok()))
        .ok_or_else(|| format!("Overlay settings missing integer {name}"))
}

fn required_u32(attributes: &BTreeMap<String, AttributeValue>, name: &str) -> Result<u32, String> {
    u32::try_from(required_i32(attributes, name)?)
        .map_err(|_| format!("Overlay settings has negative {name}"))
}

fn optional_bool(attributes: &BTreeMap<String, AttributeValue>, name: &str) -> Option<bool> {
    attributes.get(name).and_then(|value| {
        value
            .as_bool()
            .or_else(|| match value.as_string()?.as_str() {
                "true" | "1" => Some(true),
                "false" | "0" => Some(false),
                _ => None,
            })
    })
}

fn xml_error(error: xml::writer::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

fn range_error(_: std::num::TryFromIntError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Overlay user id exceeds i32")
}
