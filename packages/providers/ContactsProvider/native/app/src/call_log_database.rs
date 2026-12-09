// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! CallLogDatabaseHelper's two original process singletons and lazy OpenHelpers.
//! The normal instance captures its first CE Context; the shadow independently
//! captures the original createDeviceProtectedStorageContext result.
use super::phone_account_migration::{Kind, PhoneAccountMigration};
use native_application_abi::Reference;
use native_context_sdk::Context;
use native_database_cursor_client::CursorError;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use native_sqlite_runtime_client::{
    Database, DatabaseError, OpenHelper, OpenHelperCallbacks, WalMode,
};
use once_cell::sync::Lazy;
use std::sync::{Arc, Mutex};

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}
struct Instances {
    normal: Option<Arc<CallLogDatabaseHelper>>,
    shadow: Option<Arc<CallLogDatabaseHelper>>,
}
static CLASS_MONITOR: Lazy<Monitor> = Lazy::new(Monitor::new);
static INSTANCES: Mutex<Instances> = Mutex::new(Instances {
    normal: None,
    shadow: None,
});

struct Callbacks {
    context: Context,
    migration: Arc<PhoneAccountMigration>,
}
impl OpenHelperCallbacks for Callbacks {
    fn database_path(&self, name: &[u16]) -> Result<Vec<u16>, DatabaseError> {
        self.context
            .database_path(name)
            .map(|path| path.as_utf16().to_vec())
            .map_err(|error| DatabaseError::from_context(error.into_callback_failure()))
    }
    fn on_create(&self, database: &Database) -> Result<(), DatabaseError> {
        super::call_log_schema::create(database)
    }
    fn on_upgrade(&self, database: &Database, old: i32, _new: i32) -> Result<(), DatabaseError> {
        super::call_log_schema::upgrade(database, old, |database| {
            self.migration
                .mark_all_telephony_pending(database)
                .map_err(DatabaseError::from_context)?;
            self.migration
                .migrate_icc_to_sub_id(database)
                .map_err(DatabaseError::from_context)
        })
    }
    fn on_downgrade(
        &self,
        _database: &Database,
        _old: i32,
        _new: i32,
    ) -> Result<(), DatabaseError> {
        // This exact subclass override deliberately ignores downgrades.
        Ok(())
    }
}

pub(crate) struct CallLogDatabaseHelper {
    helper: OpenHelper,
    migration: Arc<PhoneAccountMigration>,
}
impl CallLogDatabaseHelper {
    fn new(
        context: Context,
        database_name: &str,
        source: &Reference,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let migration = Arc::new(PhoneAccountMigration::new(&context, Kind::CallLog)?);
        let helper = OpenHelper::new_with_source(
            &units(database_name),
            11,
            WalMode::Default,
            30_000,
            Callbacks {
                context,
                migration: migration.clone(),
            },
            Some(source),
        )
        .map_err(DatabaseError::into_callback_failure)?;
        Ok(Arc::new(Self { helper, migration }))
    }

    pub(crate) fn instance(
        context: &Context,
        source: &Reference,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let _class_lock = CLASS_MONITOR.enter();
        let current = INSTANCES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .normal
            .clone();
        if let Some(current) = current {
            return Ok(current);
        }
        // No Rust field loan spans the constructor's real Context/Prefs calls.
        let created = Self::new(context.clone(), "calllog.db", source)?;
        INSTANCES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .normal = Some(created.clone());
        Ok(created)
    }

    pub(crate) fn shadow_instance(
        context: &Context,
        source: &Reference,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let _class_lock = CLASS_MONITOR.enter();
        let current = INSTANCES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .shadow
            .clone();
        if let Some(current) = current {
            return Ok(current);
        }
        let context = context
            .create_device_protected_storage_context()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let created = Self::new(context, "calllog_shadow.db", source)?;
        INSTANCES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .shadow = Some(created.clone());
        Ok(created)
    }

    pub(crate) fn readable(&self) -> Result<Database, DatabaseError> {
        self.helper.readable()
    }
    pub(crate) fn writable(&self) -> Result<Database, DatabaseError> {
        self.helper.writable()
    }
    pub(crate) fn migration(&self) -> &PhoneAccountMigration {
        &self.migration
    }
    pub(crate) fn property(
        &self,
        key: Option<&[u16]>,
        default: Option<&[u16]>,
    ) -> Result<Option<Vec<u16>>, CallbackFailure> {
        super::property_utils::get_property(
            &self
                .readable()
                .map_err(DatabaseError::into_callback_failure)?,
            key,
            default,
        )
    }
    pub(crate) fn set_property(
        &self,
        key: Option<&[u16]>,
        value: Option<&[u16]>,
    ) -> Result<(), CallbackFailure> {
        super::property_utils::set_property(
            &self
                .writable()
                .map_err(DatabaseError::into_callback_failure)?,
            key,
            value,
        )
    }
    pub(crate) fn update_migration_pending(&self) -> Result<(), CallbackFailure> {
        self.migration.update_pending(
            &self
                .writable()
                .map_err(DatabaseError::into_callback_failure)?,
        )
    }
    pub(crate) fn migrate_icc_to_sub_id(&self) -> Result<(), CallbackFailure> {
        self.migration.migrate_icc_to_sub_id(
            &self
                .writable()
                .map_err(DatabaseError::into_callback_failure)?,
        )
    }
    #[allow(dead_code)] // Original migration callback helper; current v11 open does not call it.
    pub(crate) fn migrate_pending(
        &self,
        icc_id: Option<&[u16]>,
        sub_id: Option<&[u16]>,
    ) -> Result<(), CallbackFailure> {
        self.migration.migrate_pending(
            icc_id,
            sub_id,
            &self
                .writable()
                .map_err(DatabaseError::into_callback_failure)?,
        )
    }

    pub(crate) fn select_distinct_column(
        &self,
        table: &str,
        column: &str,
    ) -> Result<Vec<Vec<u16>>, CallbackFailure> {
        let mut result = Vec::<Vec<u16>>::new();
        let database = self
            .readable()
            .map_err(DatabaseError::into_callback_failure)?;
        let cursor = database
            .raw_query(
                &units(&format!("SELECT DISTINCT {column} FROM {table}")),
                None,
            )
            .map_err(CursorError::into_callback_failure)?;
        let body: Result<(), CallbackFailure> = (|| {
            cursor
                .move_to_position(-1)
                .map_err(CursorError::into_callback_failure)?;
            while cursor
                .move_to_next()
                .map_err(CursorError::into_callback_failure)?
            {
                if cursor
                    .is_null(0)
                    .map_err(CursorError::into_callback_failure)?
                {
                    continue;
                }
                if let Some(value) = cursor
                    .string(0)
                    .map_err(CursorError::into_callback_failure)?
                    .filter(|value| !value.is_empty())
                {
                    if !result.contains(&value) {
                        // Original private ArraySet<String> signed hash order;
                        // equal hashes append within their existing hash group.
                        let hash = |value: &[u16]| {
                            value.iter().fold(0_i32, |hash, unit| {
                                hash.wrapping_mul(31).wrapping_add(i32::from(*unit))
                            })
                        };
                        let index = result
                            .iter()
                            .position(|other| hash(other) > hash(&value))
                            .unwrap_or(result.len());
                        result.insert(index, value);
                    }
                }
            }
            Ok(())
        })();
        cursor.close().map_err(CursorError::into_callback_failure)?;
        body?;
        Ok(result)
    }
}
