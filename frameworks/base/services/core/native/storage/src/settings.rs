// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StorageManagerService's storage.xml read-side authority, not Package or host state.

#[cfg(target_os = "android")]
use native_framework::android_binary_xml;

use android_binary_xml::{AttributeValue, Element, Event, Reader, Writer};
use native_framework::SystemConfigFileCommitEventLogger;
use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::sync::Arc;
use xml::reader::{EventReader, XmlEvent};

#[derive(Clone, Debug)]
pub struct StorageVolumeRecord {
    pub volume_type: i32,
    pub fs_uuid: String,
    pub part_guid: Option<String>,
    pub nickname: Option<String>,
    pub user_flags: i32,
    pub created_millis: i64,
    pub last_seen_millis: i64,
    pub last_trim_millis: i64,
    pub last_bench_millis: i64,
}

impl native_framework::native_storage_listener_client::StorageVolumeRecordInfo for StorageVolumeRecord {
    fn fs_uuid(&self) -> Option<String> { Some(self.fs_uuid.clone()) }
    fn nickname(&self) -> Option<String> { self.nickname.clone() }
    fn write_typed_object(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>)
        -> Result<(), binder::StatusCode> {
        parcel.write(&1_i32)?;
        parcel.write(&self.volume_type)?;
        parcel.write(&Some(self.fs_uuid.clone()))?;
        parcel.write(&self.part_guid)?;
        parcel.write(&self.nickname)?;
        parcel.write(&self.user_flags)?;
        parcel.write(&self.created_millis)?;
        parcel.write(&self.last_seen_millis)?;
        parcel.write(&self.last_trim_millis)?;
        parcel.write(&self.last_bench_millis)
    }
}

pub struct StorageSettings {
    /// None is UUID_PRIVATE_INTERNAL, not an uninitialized or missing authority.
    pub primary_storage_uuid: Option<String>,
    // Original ArrayMap values: signed String.hashCode order, stable collision insertion.
    records: Vec<Arc<StorageVolumeRecord>>,
    commit_logger: SystemConfigFileCommitEventLogger,
}

impl Default for StorageSettings {
    fn default() -> Self {
        Self {
            primary_storage_uuid: None,
            records: Vec::new(),
            commit_logger: SystemConfigFileCommitEventLogger::new("storage-settings".to_owned()),
        }
    }
}

impl StorageSettings {
    /// Original writeSettingsLocked binary branch. The caller holds Storage mLock and has
    /// selected Xml's binary serializer; text-serializer selection is not implied by this API.
    pub fn write_binary_file(&mut self, path: &Path) -> io::Result<()> {
        self.commit_logger.on_start_write();
        let (mut file, _) = match native_framework::native_atomic_file::start_atomic_write(path) {
            Ok(stream) => stream,
            // AOSP catches only IOException; fos is null, so there is no failWrite call.
            Err(error) if native_framework::native_atomic_file::is_io_error(&error) => return Ok(()),
            Err(error) => return Err(error),
        };
        if let Err(error) = self.write_binary_settings(&mut file) {
            if !native_framework::native_atomic_file::is_io_error(&error) {
                return Err(error);
            }
            native_framework::native_atomic_file::fail_atomic_write(path, &file)?;
        } else {
            native_framework::native_atomic_file::finish_atomic_write(path, &file)?;
            self.commit_logger.on_finish_write();
        }
        Ok(())
    }

    pub fn records(&self) -> &[Arc<StorageVolumeRecord>] {
        &self.records
    }

    /// Storage's writeSettingsLocked payload for Xml's binary-serializer branch.
    /// The caller still owns AtomicFile start/finish/fail and its commit-event logger. This
    /// writes neither a separate metadata file nor a completion/readiness marker.
    pub fn write_binary_settings(&self, output: impl Write) -> io::Result<()> {
        let mut writer = Writer::new(output)?;
        writer.start_document()?;
        writer.start_tag("volumes")?;
        writer.attribute_int("version", 3)?;
        if let Some(uuid) = self.primary_storage_uuid.as_deref() {
            writer.attribute_string("primaryStorageUuid", uuid)?;
        }
        for record in &self.records {
            writer.start_tag("volume")?;
            writer.attribute_int("type", record.volume_type)?;
            writer.attribute_string("fsUuid", &record.fs_uuid)?;
            if let Some(guid) = record.part_guid.as_deref() {
                writer.attribute_string("partGuid", guid)?;
            }
            if let Some(nickname) = record.nickname.as_deref() {
                writer.attribute_string("nickname", nickname)?;
            }
            writer.attribute_int("userFlags", record.user_flags)?;
            writer.attribute_long("createdMillis", record.created_millis)?;
            writer.attribute_long("lastSeenMillis", record.last_seen_millis)?;
            writer.attribute_long("lastTrimMillis", record.last_trim_millis)?;
            writer.attribute_long("lastBenchMillis", record.last_bench_millis)?;
            writer.end_tag("volume")?;
        }
        writer.end_tag("volumes")?;
        writer.end_document()
    }

    /// Caller holds Storage's owner lock and supplies its Environment data-system path.
    /// On parse/read failure the successfully read prefix remains, just as readSettingsLocked.
    /// The caller must route errors to original system-server WTF reporting, not mark ready.
    pub fn read_settings(&mut self, path: &Path) -> io::Result<()> {
        self.records.clear();
        self.primary_storage_uuid = if primary_physical()? {
            Some("primary_physical".to_owned())
        } else {
            None
        };
        let input = match native_framework::native_atomic_file::open_atomic_read(path) {
            Ok(input) => input,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        self.read_events(input)
    }

    fn read_events(&mut self, input: impl Read) -> io::Result<()> {
        let mut input = BufReader::new(input);
        if input.fill_buf()?.starts_with(b"ABX\0") {
            let mut reader = Reader::new(input)?;
            loop {
                match reader.next_event()? {
                    Event::Start(element) => self.start_element(element)?,
                    Event::EndDocument => return Ok(()),
                    _ => {}
                }
            }
        } else {
            for event in EventReader::new(input) {
                if let XmlEvent::StartElement {
                    name, attributes, ..
                } = event.map_err(|error| invalid(error.to_string()))?
                {
                    let attributes: BTreeMap<_, _> = attributes
                        .into_iter()
                        .filter(|attribute| attribute.name.namespace.is_none())
                        .map(|attribute| {
                            (
                                attribute.name.local_name,
                                AttributeValue::String(attribute.value),
                            )
                        })
                        .collect();
                    self.start_element(Element {
                        name: name.local_name,
                        attributes,
                        attribute_types: BTreeMap::new(), // Text XML has no ABX wire type facts.
                        depth: 0,
                    })?;
                }
            }
            Ok(())
        }
    }

    fn start_element(&mut self, element: Element) -> io::Result<()> {
        match element.name.as_str() {
            "volumes" => {
                let version = element.i32("version").unwrap_or(1);
                // AOSP re-reads this property on the volumes tag, separately from the default.
                let physical = primary_physical()?;
                if version >= 3 || (version >= 2 && !physical) {
                    self.primary_storage_uuid = element.string("primaryStorageUuid");
                }
            }
            "volume" => {
                let record = StorageVolumeRecord {
                    volume_type: element
                        .i32("type")
                        .ok_or_else(|| invalid("invalid volume type"))?,
                    fs_uuid: element
                        .string("fsUuid")
                        .ok_or_else(|| invalid("missing volume fsUuid"))?,
                    part_guid: element.string("partGuid"),
                    nickname: element.string("nickname"),
                    user_flags: element
                        .i32("userFlags")
                        .ok_or_else(|| invalid("invalid volume userFlags"))?,
                    created_millis: element.i64("createdMillis").unwrap_or(0),
                    last_seen_millis: element.i64("lastSeenMillis").unwrap_or(0),
                    last_trim_millis: element.i64("lastTrimMillis").unwrap_or(0),
                    last_bench_millis: element.i64("lastBenchMillis").unwrap_or(0),
                };
                if let Some(existing) = self
                    .records
                    .iter_mut()
                    .find(|value| value.fs_uuid == record.fs_uuid)
                {
                    *existing = Arc::new(record);
                } else {
                    let hash = uuid_hash(&record.fs_uuid);
                    let index = self
                        .records
                        .iter()
                        .position(|value| uuid_hash(&value.fs_uuid) > hash)
                        .unwrap_or(self.records.len());
                    self.records.insert(index, Arc::new(record));
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn primary_physical() -> io::Result<bool> {
    rustutils::system_properties::read_bool("ro.vold.primary_physical", false)
        .map_err(|error| io::Error::new(io::ErrorKind::Other, error.to_string()))
}

fn uuid_hash(uuid: &str) -> i32 {
    uuid.encode_utf16().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
