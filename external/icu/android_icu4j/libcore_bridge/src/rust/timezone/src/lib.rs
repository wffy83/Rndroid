// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ZoneInfoDb's shared DATA initialization, ID lookup and immutable decoded-zone cache.
//! Authority: libcore_bridge/src/java/com/android/i18n/timezone/{ZoneInfoDb,TimeZoneDataFiles}.
mod basic_lru_cache;
mod zone_info_data;
mod data_abi;
mod memory_mapped_file;
mod initialization;
#[cfg(target_os = "android")]
pub mod country_time_zones;

use std::sync::Arc;
use basic_lru_cache::BasicLruCache;
use zone_info_data::{ZoneInfoData, ReadError};
use memory_mapped_file::{MappedFile, Bytes};
use initialization::Failure as LoadError;
/// Same original singleton initialization failure, retaining its actual policy/Throwable lease.
pub use initialization::Failure as InitializationFailure;

/// Original ZoneInfoDb.getInstance().getVersion(), using the same initialized DATA.
/// No new file access, version cache, default database or ICU default is introduced.
pub fn database_version() -> Result<String, Arc<InitializationFailure>> {
    initialization::get().map(|data| data._version.clone())
}

struct ZoneInfoDb {
    mapped_file: Option<MappedFile>,
    _version: String,
    ids: Vec<String>,
    byte_offsets: Vec<i32>,
    cache: BasicLruCache<String, ZoneInfoData>,
}

fn ascii(bytes: &[u8]) -> String {
    // Java's US_ASCII decoder replaces each non-ASCII byte with U+FFFD.
    bytes.iter().map(|&value| if value < 128 { value as char } else { '\u{fffd}' }).collect()
}

fn read_int(bytes: Bytes<'_>, offset: usize) -> Option<i32> {
    let value: [u8; 4] = bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?;
    Some(i32::from_be_bytes(value))
}

impl ZoneInfoDb {
    fn load(path: &str) -> Result<Option<Self>, LoadError> {
        match MappedFile::open(path)? {
            Some(mapped) => Self::read_header(mapped),
            None => Ok(None),
        }
    }

    fn read_header(mapped_file: MappedFile) -> Result<Option<Self>, LoadError> {
        let parsed = (|| {
        let bytes = mapped_file.bytes();
        let header: [u8; 12] = bytes.get(0..12)?.try_into().ok()?;
        if &header[..6] != b"tzdata" || header[11] != 0 { return None; }
        let version = ascii(&header[6..11]);
        let index_offset = read_int(bytes, 12)?;
        let data_offset = read_int(bytes, 16)?;
        let final_offset = read_int(bytes, 20)?;
        if index_offset >= data_offset || data_offset >= final_offset
            || final_offset as i64 > bytes.len() as i64 { return None; }
        let index_size = data_offset.wrapping_sub(index_offset);
        if index_size < 0 || index_size % 52 != 0 { return None; }
        let start = usize::try_from(index_offset).ok()?;
        let end = usize::try_from(data_offset).ok()?;
        let index = bytes.get(start..end)?;
        let mut ids = Vec::<String>::with_capacity(index.len() / 52);
        let mut byte_offsets = Vec::with_capacity(index.len() / 52);
        for entry in index.chunks_exact(52) {
            let name: [u8; 40] = entry.get(0..40)?.try_into().ok()?;
            let length = name.iter().position(|value| *value == 0).unwrap_or(40);
            if length == 0 || read_int(entry, 44)? < 44 { return None; }
            let id = ascii(&name[..length]);
            if ids.last().map_or(false, |previous| id <= *previous) { return None; }
            ids.push(id);
            // Original readIndex checks length, not the zone record or its offset. These are
            // validated later by ZoneInfoData on actual decoding, not by hasTimeZone.
            byte_offsets.push(read_int(entry, 40)?.wrapping_add(data_offset));
        }
        Some((version, ids, byte_offsets))
        })();
        let Some((version, ids, byte_offsets)) = parsed else {
            // ZoneInfoDb.readHeader's failure path explicitly closes its mapping.
            // Only the original ErrnoException is ignored by ZoneInfoDb.close.
            #[cfg(target_os = "android")]
            {
                let mut mapped_file = mapped_file;
                if let Err(error) = mapped_file.close() {
                    if !error.is_errno() { return Err(LoadError::original(error.into_original())); }
                }
            }
            return Ok(None);
        };
        Ok(Some(Self { mapped_file: Some(mapped_file), _version: version,
            ids, byte_offsets, cache: BasicLruCache::new(1) }))
    }

    fn load_with_fallback() -> Result<Self, LoadError> {
        // Android 14 tries the time-zone module only. A missing env value has Java's "null"
        // concatenation behavior; do not silently substitute a host or system tz database.
        let root = std::env::var("ANDROID_TZDATA_ROOT").unwrap_or_else(|_| "null".to_owned());
        Ok(Self::load(&format!("{root}/etc/tz/tzdata"))?.unwrap_or_else(|| Self {
            mapped_file: None, _version: "missing".to_owned(),
            ids: vec!["GMT".to_owned()], byte_offsets: vec![0], cache: BasicLruCache::new(1),
        }))
    }

    fn has_time_zone(&self, id: &str) -> bool {
        self.ids.binary_search_by(|candidate| candidate.as_str().cmp(id)).is_ok()
    }

    fn make_zone_info_data(&self, id: &str) -> Result<Option<Arc<ZoneInfoData>>, ReadError> {
        self.cache.get(&id.to_owned(), || {
            let Ok(index) = self.ids.binary_search_by(|candidate| candidate.as_str().cmp(id))
                else { return Ok(None); };
            // TimeZone handles its fixed GMT/UTC before consulting this database. Do not create
            // a replacement record for the missing-file fallback's nonexistent mapped data.
            let file = self.mapped_file.as_ref().ok_or_else(||
                ReadError::IllegalState("ZoneInfoDb mapped file is absent".to_owned()))?;
            ZoneInfoData::read(id, file.bytes(), self.byte_offsets[index]).map(|data| Some(Arc::new(data)))
        })
    }
}

/// Queries the original ZoneInfoDb singleton and preserves its initialization error.
pub fn has_time_zone(id: &str) -> Result<bool, Arc<InitializationFailure>> {
    initialization::get().map(|data| data.has_time_zone(id))
}
