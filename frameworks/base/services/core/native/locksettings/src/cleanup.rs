// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CleanupManager user-serial verification and ordered recovery-agent cleanup.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::locksettings_storage::{ApplicationKeyError, ApplicationKeyStorage, RecoverableKeyStoreDb,
    RecoverySnapshotStorage, SnapshotError};
use native_monitor_client::Monitor;
use native_framework::native_sqlite_runtime_client::DatabaseError;
use native_framework::native_context_impl::{ApplicationContext, ApplicationUserManager};
use std::{cell::RefCell, collections::BTreeMap, sync::Arc};

/// Failures that the original CleanupManager does not catch. Earlier effects are not rolled back.
#[derive(Debug)]
pub enum CleanupError {
    /// Original database failure and retained cause.
    Database(DatabaseError),
    /// UserManager transport/service error; never converted to a missing-user sentinel.
    User(binder::Status),
    /// Original null Context dereference in UserManager.get, before manager construction.
    NullApplicationContext,
    /// A null UserManager result is only dereferenced when serial lookup is actually needed.
    NullUserManager,
    /// Original snapshot File/Environment failure.
    Snapshot(SnapshotError),
    /// Runtime failure from the real KeyStore proxy, outside the ServiceSpecificException catch.
    Application(ApplicationKeyError),
    /// Original API 34 ArrayMap index failure after structural reentry; not a missing-user value.
    SerialMapIndex(usize),
}

struct SerialNumbers(RefCell<BTreeMap<i32, i64>>);
// Private map references never escape CleanupManager; its monitor protects every access.
unsafe impl Sync for SerialNumbers {}

/// One original manager's monitor and serial-number map, shared by verify/register calls.
pub struct CleanupManager {
    monitor: Monitor,
    serial_numbers: RefCell<Option<Arc<SerialNumbers>>>,
    database: Arc<RecoverableKeyStoreDb>,
    user_manager: Option<ApplicationUserManager>,
    snapshots: Arc<RecoverySnapshotStorage>,
    application_keys: Arc<ApplicationKeyStorage>,
}
// All RefCell access and all map-reference creation/destruction occur under this recursive
// monitor. No borrow crosses a database/Binder/log/file/proxy call and no map escapes the owner.
unsafe impl Sync for CleanupManager {}

impl CleanupManager {
    /// Original getInstance: obtain UserManager through the exact Application Context before
    /// constructing this manager. A null service stays null until its first actual operation.
    pub fn get_instance(context: Option<ApplicationContext>, snapshots: Arc<RecoverySnapshotStorage>,
        database: Arc<RecoverableKeyStoreDb>, application_keys: Arc<ApplicationKeyStorage>)
        -> Result<Self, CleanupError> {
        let user_manager = context.ok_or(CleanupError::NullApplicationContext)?
            .user_manager().map_err(CleanupError::User)?;
        Ok(Self::new(snapshots, database, user_manager, application_keys))
    }
    /// Original constructor only. RecoverableKeyStoreManager must call verify before data access.
    pub fn new(snapshots: Arc<RecoverySnapshotStorage>, database: Arc<RecoverableKeyStoreDb>,
        user_manager: Option<ApplicationUserManager>, application_keys: Arc<ApplicationKeyStorage>) -> Self {
        Self { monitor: Monitor::new(), serial_numbers: RefCell::new(None), database,
            user_manager, snapshots, application_keys }
    }

    /// Original synchronized verification, including changed-user final removal from the map.
    pub fn verify_known_users(&self) -> Result<(), CleanupError> {
        let _guard = self.monitor.enter();
        let numbers = Arc::new(SerialNumbers(RefCell::new(self.database.user_serial_numbers()
            .map_err(CleanupError::Database)?)));
        *self.serial_numbers.borrow_mut() = Some(numbers.clone());
        // Retain the original iterated map even if a reentrant invocation replaces the member.
        // MapCollections.MapIterator captures its end, but reads each live indexed entry.
        // No map borrow is held across callbacks, and reentry does not turn this into a snapshot.
        let end = numbers.0.borrow().len();
        let mut deleted = Vec::new();
        for index in 0..end {
            let (user_id, stored) = numbers.0.borrow().iter().nth(index)
                .map(|(user, serial)| (*user, *serial)).ok_or(CleanupError::SerialMapIndex(index))?;
            let current = self.serial_number(user_id)?;
            if current == -1 {
                deleted.push(user_id);
                self.remove_data_for_user(user_id)?;
            } else if stored == -1 {
                self.store_user_serial_number(user_id, current)?;
            } else if stored != current {
                deleted.push(user_id);
                self.remove_data_for_user(user_id)?;
                self.store_user_serial_number(user_id, current)?;
            }
        }
        for user_id in deleted {
            self.serial_numbers.borrow().as_ref().expect("initialized serial map")
                .0.borrow_mut().remove(&user_id);
        }
        Ok(())
    }

    /// Original synchronized registration; the uid is intentionally unused, not another cache key.
    pub fn register_recovery_agent(&self, user_id: i32, _uid: i32) -> Result<(), CleanupError> {
        let _guard = self.monitor.enter();
        if self.serial_numbers.borrow().is_none() { self.verify_known_users()?; }
        let stored = self.serial_numbers.borrow().as_ref().expect("initialized serial map")
            .0.borrow().get(&user_id).copied().unwrap_or(-1);
        if stored != -1 { return Ok(()); }
        let current = self.serial_number(user_id)?;
        if current != -1 { self.store_user_serial_number(user_id, current)?; }
        Ok(())
    }

    fn serial_number(&self, user_id: i32) -> Result<i64, CleanupError> {
        self.user_manager.as_ref().ok_or(CleanupError::NullUserManager)?
            .serial_number_for_user(user_id).map_err(CleanupError::User)
    }

    fn store_user_serial_number(&self, user_id: i32, serial: i64) -> Result<(), CleanupError> {
        native_framework::native_log_println::println(3, &"CleanupManager".to_utf16_vec(),
            &format!("Storing serial number for user {user_id}.").to_utf16_vec());
        self.serial_numbers.borrow().as_ref().expect("initialized serial map")
            .0.borrow_mut().insert(user_id, serial);
        self.database.set_user_serial_number(user_id, serial).map_err(CleanupError::Database)?;
        Ok(())
    }

    fn remove_data_for_user(&self, user_id: i32) -> Result<(), CleanupError> {
        native_framework::native_log_println::println(3, &"CleanupManager".to_utf16_vec(),
            &format!("Removing data for user {user_id}.").to_utf16_vec());
        for uid in self.database.recovery_agents(user_id).map_err(CleanupError::Database)? {
            self.snapshots.remove(uid).map_err(CleanupError::Snapshot)?;
            self.remove_all_keys_for_agent(user_id, uid)?;
        }
        self.database.remove_user_from_all_tables(user_id).map_err(CleanupError::Database)
    }

    fn remove_all_keys_for_agent(&self, user_id: i32, uid: i32) -> Result<(), CleanupError> {
        let generation = self.database.platform_key_generation_id(user_id)
            .map_err(CleanupError::Database)?;
        let keys = self.database.all_keys(user_id, uid, generation).map_err(CleanupError::Database)?;
        for alias in keys.keys() {
            match self.application_keys.delete_entry(user_id, uid, alias.as_deref()) {
                Ok(()) => {},
                Err(ApplicationKeyError::ServiceSpecific { code, message }) => {
                    let mut line: Vec<u16> = "Error while removing recoverable key "
                        .to_utf16_vec();
                    match alias {
                        Some(alias) => line.extend_from_slice(alias),
                        None => line.extend("null".encode_utf16()),
                    }
                    line.extend(" : android.os.ServiceSpecificException".encode_utf16());
                    if let Some(message) = message {
                        line.extend(": ".encode_utf16());
                        line.extend(message);
                    }
                    line.extend(format!(" (code {code})").encode_utf16());
                    native_framework::native_log_println::println(6,
                        &"CleanupManager".to_utf16_vec(), &line);
                },
                Err(error) => return Err(CleanupError::Application(error)),
            }
        }
        Ok(())
    }
}
