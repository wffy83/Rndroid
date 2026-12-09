// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#[cfg(target_os = "android")]
use native_framework::android_binary_xml;

use crate::native_uri_grants::model::{PersistedUriGrant, UriGrantError, USER_NULL};
#[cfg(test)]
use crate::native_uri_grants::model::ACCESS_MODE_FLAGS;
use android_binary_xml::{AttributeValue, Event, Reader, Writer};
use native_framework::native_atomic_file::{
    fail_atomic_write, finish_atomic_write, open_atomic_read, start_atomic_write,
};
use native_framework::native_content_runtime::ContentUri;
use std::collections::BTreeMap;
#[cfg(test)]
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use xml::reader::{EventReader, XmlEvent as ReaderEvent};
use xml::writer::{EmitterConfig, XmlEvent as WriterEvent};

const ROOT: &str = "uri-grants";
const GRANT: &str = "uri-grant";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UriGrantsStore {
    path: PathBuf,
    write_binary_xml: Option<bool>,
}

impl UriGrantsStore {
    pub fn new(path: impl Into<PathBuf>, write_binary_xml: bool) -> Self {
        Self {
            path: path.into(),
            write_binary_xml: Some(write_binary_xml),
        }
    }

    /// Original bootstrap creates AtomicFile, not Xml's serializer/configuration. The reached
    /// missing-file read does not need a write-format choice; no host-selected default is used.
    pub fn for_bootstrap(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into(), write_binary_xml: None }
    }

    pub fn for_data_root(data_root: impl AsRef<Path>, write_binary_xml: bool) -> Self {
        Self::new(
            data_root.as_ref().join("system/urigrants.xml"),
            write_binary_xml,
        )
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Applies `AtomicFile.openRead` recovery and accepts API-34 ABX plus legacy text XML.
    pub fn load(&self, now_millis: i64) -> Result<Vec<PersistedUriGrant>, UriGrantError> {
        let mut grants = Vec::new();
        self.read_grants(now_millis, |grant| { grants.push(grant); Ok(()) })?;
        Ok(grants)
    }

    /// Delivers each grant before parsing the next tag, retaining partial restore on failure.
    pub fn read_grants(&self, now_millis: i64,
        mut apply: impl FnMut(PersistedUriGrant) -> Result<(), UriGrantError>,
    ) -> Result<(), UriGrantError> {
        let input = match open_atomic_read(&self.path) {
            Ok(input) => input,
            Err(error) if native_framework::native_atomic_file::is_file_not_found(&error) => return Ok(()),
            Err(error) => return Err(read_error(error)),
        };
        let mut input = BufReader::new(input);
        if input.fill_buf().map_err(read_error)?.starts_with(b"ABX\0") {
            parse_abx(input, now_millis, &mut apply)
        } else {
            parse_text(input, now_millis, &mut apply)
        }
    }

    /// Writes the exact `uri-grants/uri-grant` schema through one AtomicFile commit.
    pub fn write(&self, grants: &[PersistedUriGrant]) -> Result<(), UriGrantError> {
        let binary = self.write_binary_xml.ok_or_else(|| UriGrantError::Unavailable(
            "UGM runtime Xml.resolveSerializer shared format selection is unfinished".to_owned()))?;
        let (mut output, _) = start_atomic_write(&self.path)
            .map_err(|error| UriGrantError::Persistence(error.to_string()))?;
        let encoded = if binary {
            write_abx(&mut output, grants)
        } else {
            write_text(&mut output, grants)
        }
        .and_then(|()| output.flush());
        if let Err(error) = encoded {
            if native_framework::native_atomic_file::is_io_error(&error) {
                fail_atomic_write(&self.path, &output)
                    .map_err(|error| UriGrantError::Persistence(error.to_string()))?;
            }
            return Err(UriGrantError::Persistence(error.to_string()));
        }
        // AOSP finishWrite owns sync/close/rename and logs their I/O failures; they do not
        // enter writeGrantedUriPermissions' failWrite catch as a second local protocol.
        finish_atomic_write(&self.path, &output)
            .map_err(|error| UriGrantError::Persistence(error.to_string()))
    }
}

fn read_error(error: io::Error) -> UriGrantError {
    if native_framework::native_atomic_file::is_io_error(&error) {
        UriGrantError::Persistence(error.to_string())
    } else {
        // Do not put an unchecked File/StrictMode failure into the IOException catch.
        UriGrantError::Unavailable(error.to_string())
    }
}

fn parse_grant(
    attributes: &BTreeMap<String, AttributeValue>,
    now_millis: i64,
) -> Result<PersistedUriGrant, UriGrantError> {
    let legacy_user = optional_i32(attributes, "userHandle").unwrap_or(USER_NULL);
    let source_user_id = if legacy_user != USER_NULL {
        legacy_user
    } else {
        required_i32(attributes, "sourceUserId")?
    };
    let target_user_id = if legacy_user != USER_NULL {
        legacy_user
    } else {
        required_i32(attributes, "targetUserId")?
    };
    let source_package = required_string(attributes, "sourcePkg")?;
    let target_package = required_string(attributes, "targetPkg")?;
    let uri = ContentUri::parse(required_string(attributes, "uri")?)
        .map_err(|error| UriGrantError::Persistence(error.to_string()))?;
    let prefix = optional_bool(attributes, "prefix").unwrap_or(false);
    let mode_flags = required_i32(attributes, "modeFlags")? as u32;
    let created_time_millis = optional_i64(attributes, "createdTime").unwrap_or(now_millis);
    Ok(PersistedUriGrant {
        source_user_id,
        target_user_id,
        source_package,
        target_package,
        uri,
        prefix,
        mode_flags,
        created_time_millis,
    })
}

fn parse_abx(input: impl Read, now_millis: i64,
    apply: &mut impl FnMut(PersistedUriGrant) -> Result<(), UriGrantError>,
) -> Result<(), UriGrantError> {
    let mut reader = Reader::new(input).map_err(read_error)?;
    loop {
        let event = reader
            .next_event()
            .map_err(read_error)?;
        let done = event == Event::EndDocument;
        if let Event::Start(element) = event {
            if element.name == GRANT { apply(parse_grant(&element.attributes, now_millis)?)?; }
        }
        if done {
            break;
        }
    }
    Ok(())
}

fn parse_text(input: impl Read, now_millis: i64,
    apply: &mut impl FnMut(PersistedUriGrant) -> Result<(), UriGrantError>,
) -> Result<(), UriGrantError> {
    for event in EventReader::new(input) {
        if let ReaderEvent::StartElement {
            name, attributes, ..
        } = event.map_err(|error| {
            if let xml::reader::ErrorKind::Io(cause) = error.kind() {
                if !native_framework::native_atomic_file::is_io_error(cause) {
                    return UriGrantError::Unavailable(error.to_string());
                }
            }
            UriGrantError::Persistence(error.to_string())
        })?
        {
            // Original loop matches uri-grant tags; it adds no root-name readiness gate.
            if name.local_name != GRANT { continue; }
            let attributes = attributes
                .into_iter()
                .map(|attribute| {
                    (
                        attribute.name.local_name,
                        AttributeValue::String(attribute.value),
                    )
                })
                .collect();
            apply(parse_grant(&attributes, now_millis)?)?;
        }
    }
    Ok(())
}

fn write_abx(output: &mut impl Write, grants: &[PersistedUriGrant]) -> io::Result<()> {
    let mut writer = Writer::new(output)?;
    writer.start_document()?;
    writer.start_tag(ROOT)?;
    for grant in grants {
        writer.start_tag(GRANT)?;
        writer.attribute_int("sourceUserId", grant.source_user_id)?;
        writer.attribute_int("targetUserId", grant.target_user_id)?;
        writer.attribute_string("sourcePkg", &grant.source_package)?;
        writer.attribute_string("targetPkg", &grant.target_package)?;
        writer.attribute_string("uri", grant.uri.encoded())?;
        writer.attribute_boolean("prefix", grant.prefix)?;
        writer.attribute_int("modeFlags", grant.mode_flags as i32)?;
        writer.attribute_long("createdTime", grant.created_time_millis)?;
        writer.end_tag(GRANT)?;
    }
    writer.end_tag(ROOT)?;
    writer.end_document()
}

fn write_text(output: &mut impl Write, grants: &[PersistedUriGrant]) -> io::Result<()> {
    let mut writer = EmitterConfig::new()
        .perform_indent(true)
        .write_document_declaration(true)
        .create_writer(output);
    writer
        .write(WriterEvent::start_element(ROOT))
        .map_err(xml_error)?;
    for grant in grants {
        let source_user_id = grant.source_user_id.to_string();
        let target_user_id = grant.target_user_id.to_string();
        let prefix = grant.prefix.to_string();
        let mode_flags = grant.mode_flags.to_string();
        let created_time = grant.created_time_millis.to_string();
        writer
            .write(
                WriterEvent::start_element(GRANT)
                    .attr("sourceUserId", &source_user_id)
                    .attr("targetUserId", &target_user_id)
                    .attr("sourcePkg", &grant.source_package)
                    .attr("targetPkg", &grant.target_package)
                    .attr("uri", grant.uri.encoded())
                    .attr("prefix", &prefix)
                    .attr("modeFlags", &mode_flags)
                    .attr("createdTime", &created_time),
            )
            .map_err(xml_error)?;
        writer
            .write(WriterEvent::end_element())
            .map_err(xml_error)?;
    }
    writer.write(WriterEvent::end_element()).map_err(xml_error)
}

fn required_string(
    attributes: &BTreeMap<String, AttributeValue>,
    name: &str,
) -> Result<String, UriGrantError> {
    attributes
        .get(name)
        .and_then(AttributeValue::as_string)
        .ok_or_else(|| UriGrantError::Persistence(format!("uri-grant missing {name}")))
}

fn required_i32(
    attributes: &BTreeMap<String, AttributeValue>,
    name: &str,
) -> Result<i32, UriGrantError> {
    attributes
        .get(name)
        .and_then(AttributeValue::as_i32)
        .ok_or_else(|| UriGrantError::Persistence(format!("uri-grant missing {name}")))
}

fn optional_i32(attributes: &BTreeMap<String, AttributeValue>, name: &str) -> Option<i32> {
    attributes.get(name).and_then(AttributeValue::as_i32)
}

fn optional_i64(attributes: &BTreeMap<String, AttributeValue>, name: &str) -> Option<i64> {
    attributes.get(name).and_then(AttributeValue::as_i64)
}

fn optional_bool(attributes: &BTreeMap<String, AttributeValue>, name: &str) -> Option<bool> {
    attributes.get(name).and_then(AttributeValue::as_bool)
}

fn xml_error(error: xml::writer::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temporary_root() -> PathBuf {
        std::env::temp_dir().join(format!(
            "native-uri-grants-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn grant() -> PersistedUriGrant {
        PersistedUriGrant {
            source_user_id: 0,
            target_user_id: 10,
            source_package: "camera".to_owned(),
            target_package: "social".to_owned(),
            uri: ContentUri::parse("content://camera/images/1").unwrap(),
            prefix: true,
            mode_flags: ACCESS_MODE_FLAGS,
            created_time_millis: 123,
        }
    }

    #[test]
    fn atomic_abx_round_trip_and_legacy_user_handle() {
        let root = temporary_root();
        let store = UriGrantsStore::for_data_root(&root, true);
        store.write(&[grant()]).unwrap();
        assert!(fs::read(store.path()).unwrap().starts_with(b"ABX\0"));
        assert_eq!(store.load(999).unwrap(), vec![grant()]);

        let legacy = br#"<?xml version="1.0"?><uri-grants><uri-grant userHandle="4" sourcePkg="a" targetPkg="b" uri="content://a/x" modeFlags="1"/></uri-grants>"#;
        fs::write(store.path(), legacy).unwrap();
        let loaded = store.load(999).unwrap();
        assert_eq!(loaded[0].source_user_id, 4);
        assert_eq!(loaded[0].target_user_id, 4);
        assert_eq!(loaded[0].created_time_millis, 999);
        fs::remove_dir_all(root).unwrap();
    }
}
