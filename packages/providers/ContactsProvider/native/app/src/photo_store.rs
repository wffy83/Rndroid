// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original PhotoStore directory scan and startup cleanup. File operations
//! target the shared java.io.File owner; SQLite remains the shared Framework DB.
use super::contacts_database::ContactsDatabaseHelper;
use native_file_path_client::{FilePath, OperationError, PathError, QueryError};
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use native_sqlite_runtime_client::{Database, DatabaseError};
use once_cell::sync::Lazy;
use std::sync::{Arc, Mutex};

static MKDIRS_LOCK: Lazy<Monitor> = Lazy::new(Monitor::new);

fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
fn file_failure(error: OperationError) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}
pub(crate) fn path_failure(error: PathError) -> CallbackFailure {
    file_failure(OperationError::Path(error))
}
fn query_failure(error: QueryError) -> CallbackFailure {
    file_failure(OperationError::FileSystem(error))
}
fn hash(key: i64) -> i32 {
    (key ^ ((key as u64 >> 32) as i64)) as i32
}
fn insert_key(set: &mut Vec<i64>, key: i64) {
    if !set.contains(&key) {
        let index = set
            .iter()
            .position(|other| hash(*other) > hash(key))
            .unwrap_or(set.len());
        set.insert(index, key);
    }
}

pub(crate) struct Entry {
    pub(crate) id: i64,
    pub(crate) size: i64,
    #[allow(dead_code)] // Original absolute-path capture; file serving is outside startup.
    pub(crate) path: Vec<u16>,
}
impl Entry {
    fn new(file: &FilePath) -> Result<Arc<Self>, CallbackFailure> {
        let id = native_long_sdk::parse_long(Some(file.name()))?;
        let size = file.length().map_err(query_failure)?;
        let path = file
            .absolute_file()
            .map_err(path_failure)?
            .as_utf16()
            .to_vec();
        Ok(Arc::new(Self { id, size, path }))
    }
}

struct State {
    // Original private ArrayMap<Long,Entry>: signed Long hash order and equal
    // hash insertion order; the stored object is the same immutable Entry Arc.
    entries: Vec<(i64, Arc<Entry>)>,
    total_size: i64,
    database: Option<Arc<Database>>,
}

pub(crate) struct PhotoStore {
    store_path: FilePath,
    helper: Arc<ContactsDatabaseHelper>,
    state: Mutex<State>,
}
impl PhotoStore {
    pub(crate) fn new(
        root: &FilePath,
        helper: Arc<ContactsDatabaseHelper>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let store_path = root.child(Some(&units("photos"))).map_err(path_failure)?;
        {
            let _monitor = MKDIRS_LOCK.enter();
            if !store_path.exists().map_err(query_failure)?
                && !store_path.mkdirs().map_err(file_failure)?
            {
                let mut message = units("Unable to create photo storage directory ");
                message.extend_from_slice(store_path.as_utf16());
                return Err(native_throwable_sdk::runtime_exception_message(Some(
                    &message,
                )));
            }
        }
        let created = Arc::new(Self {
            store_path,
            helper,
            state: Mutex::new(State {
                entries: Vec::new(),
                total_size: 0,
                database: None,
            }),
        });
        created.initialize()?;
        Ok(created)
    }

    pub(crate) fn initialize(&self) -> Result<(), CallbackFailure> {
        let Some(files) = self.store_path.list_files().map_err(query_failure)? else {
            // The original returns here without obtaining a writable DB. Do
            // not turn a null file listing into a successfully opened store.
            return Ok(());
        };
        for file in files {
            match Entry::new(&file) {
                Ok(entry) => self.put_entry(entry),
                Err(error)
                    if native_throwable_sdk::has_catch_membership(
                        &error,
                        native_throwable_sdk::CatchMembership::NumberFormat,
                    ) =>
                {
                    self.cleanup_file(&file)?
                }
                Err(error) => return Err(error),
            }
        }
        let database = self
            .helper
            .writable()
            .map_err(DatabaseError::into_callback_failure)?;
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .database = Some(Arc::new(database));
        Ok(())
    }

    fn put_entry(&self, entry: Arc<Entry>) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(index) = state.entries.iter().position(|(key, _)| *key == entry.id) {
            state.total_size = state
                .total_size
                .wrapping_add(entry.size.wrapping_sub(state.entries[index].1.size));
            state.entries[index].1 = entry;
        } else {
            state.total_size = state.total_size.wrapping_add(entry.size);
            let index = state
                .entries
                .iter()
                .position(|(key, _)| hash(*key) > hash(entry.id))
                .unwrap_or(state.entries.len());
            state.entries.insert(index, (entry.id, entry));
        }
    }

    fn cleanup_file(&self, file: &FilePath) -> Result<(), CallbackFailure> {
        if !file.delete().map_err(query_failure)? {
            // Preserve the original (unusual) Log.d(tag, message) spelling;
            // "%s" really belongs to the tag, not a formatting placeholder.
            let absolute = file.absolute_file().map_err(path_failure)?;
            native_log_output::debug_nullable(
                native_log_output::MAIN,
                Some(&units("Could not clean up file %s")),
                Some(absolute.as_utf16()),
            )?;
        }
        Ok(())
    }

    pub(crate) fn remove(&self, id: i64) -> Result<(), CallbackFailure> {
        let file = self
            .store_path
            .child(Some(&units(&id.to_string())))
            .map_err(path_failure)?;
        self.cleanup_file(&file)?;
        let database = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(index) = state.entries.iter().position(|(key, _)| *key == id) {
                let entry = state.entries.remove(index).1;
                state.total_size = state.total_size.wrapping_sub(entry.size);
            }
            state.database.clone()
        }
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // No Rust storage loan spans SQLite; the removed map entry and size
        // prefix remain committed if this original delete fails.
        database
            .delete(
                &units("photo_files"),
                Some(&units("photo_files._id=?")),
                &[Some(&units(&id.to_string()))],
            )
            .map_err(DatabaseError::into_callback_failure)?;
        Ok(())
    }

    pub(crate) fn cleanup(&self, keys_in_use: &[i64]) -> Result<Vec<i64>, CallbackFailure> {
        let mut remove = Vec::new();
        {
            let state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for (id, _) in &state.entries {
                insert_key(&mut remove, *id);
            }
        }
        remove.retain(|id| !keys_in_use.contains(id));
        if !remove.is_empty() {
            native_log_output::debug_nullable(
                native_log_output::MAIN,
                Some(&units("PhotoStore")),
                Some(&units(&format!(
                    "cleanup removing {} entries",
                    remove.len()
                ))),
            )?;
            for id in remove {
                self.remove(id)?;
            }
        }
        let mut missing = Vec::new();
        for id in keys_in_use {
            insert_key(&mut missing, *id);
        }
        // Original subtracts the live map after all removals, not its earlier
        // snapshot; callbacks/failed deletes never use a fictitious empty map.
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        missing.retain(|id| !state.entries.iter().any(|(key, _)| key == id));
        Ok(missing)
    }
}
